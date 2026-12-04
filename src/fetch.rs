//! Fetching a file from where it is published, checked against its pin: its size and its
//! SHA-256. It comes into a part beside its place (`<name>.part`) and takes its place once it
//! checks, so a file in its place is always whole. A fetch that is stopped, cut off or ended
//! with the launcher leaves its part, and the next one goes on from where the part ends; a part
//! that turns out not to check is let go. A fetch that failed says whether asking again may go
//! on (`Miss::Cut`) or not (`Miss::Failed`), in a few words and in full.

use std::{
    fs::{File, OpenOptions},
    io::{Read as _, Seek as _, SeekFrom, Write as _},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use image_desk_catalog::USER_AGENT;
use sha2::{Digest as _, Sha256};

use crate::machine::Halt;

/// How often the progress is told: every so many bytes.
const TELL_EVERY: u64 = 256 * 1024;

/// What is read or written at a time.
const CHUNK: usize = 256 * 1024;

/// How many times in a row a file that does not come on is asked again before its fetch fails.
pub const TRIES: u32 = 5;

/// How long to wait before asking again a file that has failed `failed` times in a row without
/// coming on: 2, 4, 8, 16 and 30 seconds, and none after the fifth.
#[must_use]
pub fn backoff(failed: u32) -> Option<Duration> {
    let seconds = match failed {
        0 | 1 => 2,
        2 => 4,
        3 => 8,
        4 => 16,
        5 => 30,
        _ => return None,
    };
    Some(Duration::from_secs(seconds))
}

/// How many times in a row a file has failed without coming on, `failed` times before, once
/// more it failed after it came on (`progressed`) or not.
#[must_use]
pub fn tally(failed: u32, progressed: bool) -> u32 {
    if progressed { 1 } else { failed + 1 }
}

/// A file as it is pinned: where it is fetched from, its SHA-256 and its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pin<'a> {
    pub url: &'a str,
    pub sha256: &'a str,
    pub size: u64,
}

/// What a fetch tells as it goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// So many bytes of what the part holds, of `of`, are read to check them.
    Checking { done: u64, of: u64 },
    /// So many bytes of the file, of `of`, are there.
    Fetched { done: u64, of: u64 },
}

/// Why something failed: in a few words for the window, and in full (the address, the values,
/// the cause) for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Why {
    pub short: String,
    pub full: String,
}

/// Why a fetch did not put the file in its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Miss {
    Stopped,
    /// It may pass, and asking again goes on from what came: no connection, one cut off or
    /// stalled, or a publisher failing for now (5xx).
    Cut(Why),
    /// Asking again would not change it: the publisher refused, the file did not check, or it
    /// could not be written.
    Failed(Why),
}

impl From<Miss> for Halt {
    fn from(miss: Miss) -> Self {
        match miss {
            Miss::Stopped => Self::Stopped,
            Miss::Cut(why) | Miss::Failed(why) => Self::Failed(why.full),
        }
    }
}

/// The part a file to be at `to` comes into.
#[must_use]
pub fn part(to: &Path) -> PathBuf {
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    PathBuf::from(part)
}

/// How a fetch goes on, by what the publisher answered to a request for the bytes from `from`
/// on (all of them for 0) of a file of `size`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The bytes from `from` on come: they go after the part.
    Append,
    /// The whole file comes: the part is let go.
    Restart,
    /// The publisher has nothing from `from` on: the part is let go and all is asked for.
    Again,
    /// The publisher fails for now, for this reason: it may be asked again later.
    Failing(String),
    /// Nothing comes, for this reason.
    Refused(String),
}

/// What the publisher's answer of `status`, with its `Content-Range`, means for a fetch from
/// `from` of a file of `size`.
#[must_use]
pub fn answer(status: u16, range: Option<&str>, from: u64, size: u64) -> Answer {
    match status {
        200 => Answer::Restart,
        206 if from > 0 && range == Some(&format!("bytes {from}-{}/{size}", size - 1)) => {
            Answer::Append
        }
        206 => Answer::Refused(format!(
            "配布元が頼んでいない範囲を返しました（{}）",
            range.unwrap_or("範囲の指定なし")
        )),
        416 if from > 0 => Answer::Again,
        401 => Answer::Refused("配布元が認証を求めています（HTTP 401）".to_owned()),
        403 => Answer::Refused(
            "配布元が取得を許していません（HTTP 403）。認証の要る配布元かもしれません".to_owned(),
        ),
        404 | 410 => Answer::Refused(format!("配布元にファイルがありません（HTTP {status}）")),
        500..=599 => Answer::Failing(format!("配布元が HTTP {status} を返しました")),
        _ => Answer::Refused(format!("配布元が HTTP {status} を返しました")),
    }
}

/// The client the launcher fetches with.
pub(crate) fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(30))
        // for each read: a connection that stalls this long has failed
        .timeout(Duration::from_mins(1))
        .build()
        .map_err(|error| error.to_string())
}

/// The text at `url`, such as a catalog.
///
/// # Errors
///
/// Why it could not be read: no connection, the publisher's answer, or what cut it off.
pub fn text(url: &str) -> Result<String, Why> {
    let why = |short: String, detail: &dyn std::fmt::Display| Why {
        full: format!("{url}: {short}: {detail}"),
        short,
    };
    let response = client()
        .map_err(|error| why("配布元につながりません".to_owned(), &error))?
        .get(url)
        .send()
        .map_err(|error| why("配布元につながりません".to_owned(), &whole(&error)))?;
    let status = response.status();
    if !status.is_success() {
        return Err(why(
            format!("配布元が HTTP {} を返しました", status.as_u16()),
            &status,
        ));
    }
    response
        .text()
        .map_err(|error| why("途中で切れました".to_owned(), &whole(&error)))
}

/// A failure of the fetch of `url` that may pass: `short`, and in full with `detail`.
fn cut_off(url: &str, short: &str, detail: Option<&dyn std::fmt::Display>) -> Miss {
    Miss::Cut(Why {
        short: short.to_owned(),
        full: match detail {
            Some(detail) => format!("{url}: {short}: {detail}"),
            None => format!("{url}: {short}"),
        },
    })
}

/// A failure of the fetch of `url` that will not pass.
fn failed(url: &str, short: &str, detail: Option<&dyn std::fmt::Display>) -> Miss {
    Miss::Failed(Why {
        short: short.to_owned(),
        full: match detail {
            Some(detail) => format!("{url}: {short}: {detail}"),
            None => format!("{url}: {short}"),
        },
    })
}

/// The part at `path` could not be read or written.
fn unwritten(path: &Path, error: &std::io::Error) -> Miss {
    Miss::Failed(Why {
        short: "書き込めませんでした".to_owned(),
        full: format!("{}: {error}", path.display()),
    })
}

pub struct Fetcher {
    client: reqwest::blocking::Client,
}

impl Fetcher {
    /// # Errors
    ///
    /// When the system has no TLS to fetch with.
    pub fn new() -> Result<Self, String> {
        Ok(Self { client: client()? })
    }

    /// Fetches `pin` to `to`, going on from the part a fetch before left, telling `progress`
    /// how much of the part is read to check it and how much of the file has come. Setting
    /// `stop` stops it, leaving the part.
    ///
    /// # Errors
    ///
    /// When it is stopped, or the file cannot be fetched or does not check.
    pub fn fetch(
        &self,
        pin: &Pin,
        to: &Path,
        stop: &AtomicBool,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<(), Miss> {
        let part = part(to);
        let mut from = std::fs::metadata(&part).map_or(0, |meta| meta.len());
        if from > pin.size {
            from = 0;
        }
        // what the part holds already is checked along with what comes
        let mut digest = if from > 0 {
            let held = File::open(&part).map_err(|error| unwritten(&part, &error))?;
            digest(held, from, stop, &mut |done| {
                progress(Progress::Checking { done, of: from });
            })
            .map_err(|halt| match halt {
                Halt::Stopped => Miss::Stopped,
                Halt::Failed(why) => Miss::Failed(Why {
                    short: "途中のファイルを読めませんでした".to_owned(),
                    full: format!("{}: {why}", part.display()),
                }),
            })?
        } else {
            Sha256::new()
        };
        if from < pin.size {
            let mut response = self.ask(pin, from)?;
            match answer(
                response.status().as_u16(),
                response
                    .headers()
                    .get(reqwest::header::CONTENT_RANGE)
                    .and_then(|range| range.to_str().ok()),
                from,
                pin.size,
            ) {
                Answer::Append => {}
                Answer::Restart => (from, digest) = (0, Sha256::new()),
                Answer::Again => {
                    (from, digest) = (0, Sha256::new());
                    response = self.ask(pin, 0)?;
                    match answer(response.status().as_u16(), None, 0, pin.size) {
                        Answer::Failing(why) => return Err(cut_off(pin.url, &why, None)),
                        Answer::Refused(why) => return Err(failed(pin.url, &why, None)),
                        Answer::Append | Answer::Restart | Answer::Again => {}
                    }
                }
                Answer::Failing(why) => return Err(cut_off(pin.url, &why, None)),
                Answer::Refused(why) => return Err(failed(pin.url, &why, None)),
            }
            let mut file = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(&part)
                .map_err(|error| unwritten(&part, &error))?;
            file.set_len(from)
                .and_then(|()| file.seek(SeekFrom::Start(from)).map(|_| ()))
                .map_err(|error| unwritten(&part, &error))?;
            come(
                &mut response,
                &mut file,
                &mut digest,
                from,
                pin,
                stop,
                progress,
                &part,
            )?;
        }
        let sha256 = hex(&digest.finalize());
        if sha256 != pin.sha256 {
            let _ = std::fs::remove_file(&part);
            let values = format!(
                "{sha256}。決められた物は {}、{} バイト",
                pin.sha256, pin.size
            );
            return Err(failed(pin.url, "SHA-256 が一致しません", Some(&values)));
        }
        std::fs::rename(&part, to).map_err(|error| unwritten(to, &error))
    }

    /// Fetches `pin` to `to` as `fetch` does, asking it again by itself while it is cut off,
    /// going on from its part: after each wait of `backoff`, counted anew whenever the part came
    /// on. `waiting` is told each wait, the how manyth time in a row it is and why, and waits:
    /// it says whether the wait ran its course (or was stopped).
    ///
    /// # Errors
    ///
    /// When it is stopped, fails for good, or does not come on `TRIES` times in a row (failed
    /// for good, saying so).
    pub fn fetch_again(
        &self,
        pin: &Pin,
        to: &Path,
        stop: &AtomicBool,
        progress: &mut dyn FnMut(Progress),
        waiting: &mut dyn FnMut(Duration, u32, &Why) -> bool,
    ) -> Result<(), Miss> {
        let part = part(to);
        let held = || std::fs::metadata(&part).map_or(0, |meta| meta.len());
        let mut failed = 0;
        loop {
            let before = held();
            let why = match self.fetch(pin, to, stop, progress) {
                Err(Miss::Cut(why)) => why,
                done => return done,
            };
            // it came on if its part is longer than before: one started over is not
            failed = tally(failed, held() > before);
            let Some(after) = backoff(failed) else {
                return Err(Miss::Failed(Why {
                    short: format!("{}。{TRIES} 回続けて続きを取得できませんでした", why.short),
                    full: format!("{}（{TRIES} 回続けて進みませんでした）", why.full),
                }));
            };
            if !waiting(after, failed, &why) {
                return Err(Miss::Stopped);
            }
        }
    }

    /// Asks for the bytes of `pin` from `from` on.
    fn ask(&self, pin: &Pin, from: u64) -> Result<reqwest::blocking::Response, Miss> {
        let mut request = self.client.get(pin.url);
        if from > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={from}-"));
        }
        request
            .send()
            .map_err(|error| cut_off(pin.url, "配布元につながりません", Some(&whole(&error))))
    }
}

/// Writes what comes in `response` after the `from` bytes of `file` (the part at `part`) and
/// into `digest`, up to the size of `pin`.
#[expect(
    clippy::too_many_arguments,
    reason = "the one loop of a fetch, with all it reads and writes"
)]
fn come(
    response: &mut reqwest::blocking::Response,
    file: &mut File,
    digest: &mut Sha256,
    from: u64,
    pin: &Pin,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
    part: &Path,
) -> Result<(), Miss> {
    let cut = |done: u64, why: &dyn std::fmt::Display| {
        cut_off(
            pin.url,
            "途中で切れました",
            Some(&format!("{done} / {} バイト: {why}", pin.size)),
        )
    };
    let mut buffer = vec![0; CHUNK];
    let (mut done, mut told) = (from, from);
    progress(Progress::Fetched { done, of: pin.size });
    while done < pin.size {
        if stop.load(Ordering::Relaxed) {
            return Err(Miss::Stopped);
        }
        let read = response
            .read(&mut buffer)
            .map_err(|error| cut(done, &whole(&error)))?;
        if read == 0 {
            return Err(cut(done, &"配布元が送るのをやめました"));
        }
        // more than the file has is not kept
        let read = read.min(usize::try_from(pin.size - done).unwrap_or(usize::MAX));
        digest.update(&buffer[..read]);
        file.write_all(&buffer[..read])
            .map_err(|error| unwritten(part, &error))?;
        done += read as u64;
        if done - told >= TELL_EVERY || done == pin.size {
            progress(Progress::Fetched { done, of: pin.size });
            told = done;
        }
    }
    file.sync_all().map_err(|error| unwritten(part, &error))?;
    // what would come beyond its size is another file than the one pinned
    let mut more = [0; 1];
    if matches!(response.read(&mut more), Ok(read) if read > 0) {
        let _ = std::fs::remove_file(part);
        let size = format!("{} バイト", pin.size);
        return Err(failed(pin.url, "決められた大きさを超えました", Some(&size)));
    }
    Ok(())
}

/// Whether the file at `path` is the one of `pin`, reading it all and telling `progress` how
/// much of it is read; `stop` stops the reading.
///
/// # Errors
///
/// When it is stopped.
pub fn checks(
    path: &Path,
    pin: &Pin,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<bool, Halt> {
    let Ok(file) = File::open(path) else {
        return Ok(false);
    };
    if file.metadata().map(|meta| meta.len()).ok() != Some(pin.size) {
        return Ok(false);
    }
    match digest(file, pin.size, stop, &mut |done| progress(done, pin.size)) {
        Ok(digest) => Ok(hex(&digest.finalize()) == pin.sha256),
        Err(Halt::Stopped) => Err(Halt::Stopped),
        Err(Halt::Failed(_)) => Ok(false),
    }
}

/// The SHA-256 of the first `length` bytes of `file`, telling `progress` how many are read
/// every so often and at the end.
fn digest(
    mut file: File,
    length: u64,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<Sha256, Halt> {
    let mut digest = Sha256::new();
    let mut buffer = vec![0; CHUNK];
    let (mut done, mut told) = (0, 0);
    while done < length {
        if stop.load(Ordering::Relaxed) {
            return Err(Halt::Stopped);
        }
        let want = usize::try_from(length - done).map_or(CHUNK, |left| left.min(CHUNK));
        let read = file
            .read(&mut buffer[..want])
            .map_err(|error| Halt::Failed(error.to_string()))?;
        if read == 0 {
            return Err(Halt::Failed("the file ended early".to_owned()));
        }
        digest.update(&buffer[..read]);
        done += read as u64;
        if done - told >= 64 * TELL_EVERY || done == length {
            progress(done);
            told = done;
        }
    }
    Ok(digest)
}

/// An error with what caused it, each cause after the one before.
fn whole(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(next) = cause {
        let more = next.to_string();
        if !text.contains(&more) {
            text.push_str(": ");
            text.push_str(&more);
        }
        cause = next.source();
    }
    text
}

/// The lowercase hexadecimal of `bytes`.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Route, Server, sha256};

    /// Bigger than a tell of progress, so that a fetch can be stopped or cut off within it.
    fn body() -> Vec<u8> {
        (0..u32::try_from(3 * TELL_EVERY).unwrap())
            .map(|at| u8::try_from(at % 251).unwrap())
            .collect()
    }

    struct Fetched {
        result: Result<(), Miss>,
        /// What came, as told.
        told: Vec<(u64, u64)>,
        /// What was read of the part, as told.
        checked: Vec<(u64, u64)>,
    }

    fn pin_of<'a>(url: &'a str, body: &[u8]) -> Pin<'a> {
        Pin {
            url,
            sha256: Box::leak(sha256(body).into_boxed_str()),
            size: body.len() as u64,
        }
    }

    fn fetch(pin: &Pin, to: &Path, stop_after: Option<u64>) -> Fetched {
        let stop = AtomicBool::new(false);
        let (mut told, mut checked) = (Vec::new(), Vec::new());
        let result =
            Fetcher::new()
                .unwrap()
                .fetch(pin, to, &stop, &mut |progress| match progress {
                    Progress::Fetched { done, of } => {
                        told.push((done, of));
                        if stop_after.is_some_and(|after| done >= after) {
                            stop.store(true, Ordering::Relaxed);
                        }
                    }
                    Progress::Checking { done, of } => checked.push((done, of)),
                });
        Fetched {
            result,
            told,
            checked,
        }
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// Why a fetch failed for good.
    fn failed(fetched: Fetched) -> Why {
        match fetched.result {
            Err(Miss::Failed(why)) => why,
            other => panic!("not failed for good: {other:?}"),
        }
    }

    /// Why a fetch failed for a reason that may pass.
    fn cut(fetched: Fetched) -> Why {
        match fetched.result {
            Err(Miss::Cut(why)) => why,
            other => panic!("not cut off: {other:?}"),
        }
    }

    #[test]
    fn a_ranged_answer_goes_on_from_the_part_and_a_whole_one_starts_again() {
        let size = 1000;
        assert_eq!(
            answer(206, Some("bytes 400-999/1000"), 400, size),
            Answer::Append
        );
        assert_eq!(answer(200, None, 400, size), Answer::Restart);
        assert_eq!(answer(200, None, 0, size), Answer::Restart);
        assert_eq!(answer(416, None, 400, size), Answer::Again);
        for (status, range, from) in [
            (206, Some("bytes 0-999/1000"), 400),
            (206, Some("bytes 400-999/2000"), 400),
            (206, None, 400),
            (206, Some("bytes 0-999/1000"), 0),
            (416, None, 0),
        ] {
            assert!(
                matches!(answer(status, range, from, size), Answer::Refused(_)),
                "{status} {range:?} from {from}"
            );
        }
    }

    #[test]
    fn a_refusal_says_whether_the_publisher_wants_a_login_or_has_no_such_file() {
        let why = |status| match answer(status, None, 0, 10) {
            Answer::Refused(why) => why,
            other => panic!("{status}: {other:?}"),
        };
        assert!(why(401).contains("認証"), "{}", why(401));
        assert!(why(403).contains("認証"), "{}", why(403));
        assert!(why(404).contains("ファイルがありません"), "{}", why(404));
        assert!(why(429).contains("429"), "{}", why(429));
    }

    #[test]
    fn a_publisher_failing_for_now_is_asked_again_later() {
        for status in [500, 502, 503, 504] {
            let Answer::Failing(why) = answer(status, None, 400, 1000) else {
                panic!("{status}");
            };
            assert!(why.contains(&status.to_string()), "{why}");
        }
    }

    #[test]
    fn a_file_that_checks_takes_its_place_and_leaves_no_part() {
        let body = body();
        let server = Server::start(vec![("/a.bin", body.clone())]);
        let url = server.url("/a.bin");
        let pin = pin_of(&url, &body);
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.bin");
        let fetched = fetch(&pin, &to, None);
        assert_eq!(fetched.result, Ok(()));
        assert_eq!(std::fs::read(&to).unwrap(), body);
        assert_eq!(
            fetched.told.last(),
            Some(&(pin.size, pin.size)),
            "all is told"
        );
        assert_eq!(entries(dir.path()), ["a.bin"], "nothing beside it");
    }

    #[test]
    fn a_stopped_fetch_keeps_its_part_and_the_next_goes_on_from_it() {
        let body = body();
        let server = Server::start(vec![("/a.bin", body.clone())]);
        let url = server.url("/a.bin");
        let pin = pin_of(&url, &body);
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.bin");
        let stopped = fetch(&pin, &to, Some(TELL_EVERY));
        assert_eq!(stopped.result, Err(Miss::Stopped));
        assert_eq!(entries(dir.path()), ["a.bin.part"], "not in its place");
        let kept = std::fs::metadata(part(&to)).unwrap().len();
        assert!(kept >= TELL_EVERY && kept < pin.size, "{kept}");

        let again = fetch(&pin, &to, None);
        assert_eq!(again.result, Ok(()));
        assert_eq!(std::fs::read(&to).unwrap(), body);
        assert_eq!(
            again.checked.last(),
            Some(&(kept, kept)),
            "what the part holds is read first"
        );
        assert_eq!(again.told[0], (kept, pin.size), "it goes on from the part");
        assert_eq!(
            server.ranges(),
            [None, Some(format!("bytes={kept}-"))],
            "the rest alone is asked for"
        );
        assert_eq!(entries(dir.path()), ["a.bin"]);
    }

    #[test]
    fn a_fetch_cut_off_says_so_keeps_its_part_and_goes_on_through_a_redirect() {
        let body = body();
        let server = Server::routes(vec![
            ("/cut", Route::Cut(body.clone(), 300_000)),
            ("/moved", Route::Moved("/cut".to_owned())),
        ]);
        let url = server.url("/moved");
        let pin = pin_of(&url, &body);
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.bin");
        let why = cut(fetch(&pin, &to, None));
        assert_eq!(why.short, "途中で切れました");
        assert!(why.full.contains(&url), "{}", why.full);
        assert!(
            why.full
                .contains(&format!("300000 / {} バイト", body.len())),
            "{}",
            why.full
        );
        assert_eq!(
            std::fs::metadata(part(&to)).unwrap().len(),
            300_000,
            "what came is kept"
        );

        // the publisher sends it whole again; the rest is asked of where the address leads
        server.route("/cut", Route::Body(body.clone()));
        let again = fetch(&pin, &to, None);
        assert_eq!(again.result, Ok(()));
        assert_eq!(std::fs::read(&to).unwrap(), body);
        assert_eq!(
            server.asked(),
            ["/moved", "/cut", "/moved", "/cut"],
            "through the redirect both times"
        );
        assert_eq!(
            server.ranges()[3],
            Some("bytes=300000-".to_owned()),
            "the range goes along the redirect"
        );
    }

    #[test]
    fn a_publisher_that_sends_it_whole_again_has_the_part_started_over() {
        let body = body();
        let server = Server::routes(vec![("/a.bin", Route::Whole(body.clone()))]);
        let url = server.url("/a.bin");
        let pin = pin_of(&url, &body);
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.bin");
        std::fs::write(part(&to), b"a beginning of something else").unwrap();
        assert_eq!(fetch(&pin, &to, None).result, Ok(()));
        assert_eq!(std::fs::read(&to).unwrap(), body);
    }

    #[test]
    fn a_part_longer_than_the_publisher_has_is_started_over() {
        let body = body();
        let server = Server::start(vec![("/a.bin", body.clone())]);
        let url = server.url("/a.bin");
        let pin = pin_of(&url, &body);
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.bin");
        // the publisher's file is shorter than the part, which says it is longer
        let short = Pin {
            size: pin.size + 10,
            ..pin
        };
        let mut long = body.clone();
        long.extend([0; 5]);
        std::fs::write(part(&to), &long).unwrap();
        let why = cut(fetch(&short, &to, None));
        assert_eq!(why.short, "途中で切れました");
        // as the publisher has it, from the start
        assert_eq!(
            server.ranges(),
            [Some(format!("bytes={}-", long.len())), None]
        );
    }

    #[test]
    fn a_file_that_does_not_check_is_refused_and_not_kept() {
        let other = body();
        let server = Server::start(vec![("/a.bin", other.clone())]);
        let url = server.url("/a.bin");
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.bin");

        // another file of the same size
        let pin = Pin {
            sha256: Box::leak(sha256(b"pinned").into_boxed_str()),
            ..pin_of(&url, &other)
        };
        let why = failed(fetch(&pin, &to, None));
        assert_eq!(why.short, "SHA-256 が一致しません");
        for told in [url.as_str(), pin.sha256, &sha256(&other)] {
            assert!(why.full.contains(told), "{told}: {}", why.full);
        }
        assert_eq!(entries(dir.path()), Vec::<String>::new(), "nothing is kept");

        // more than its size
        let pin = pin_of(&url, &other[..10]);
        let why = failed(fetch(&pin, &to, None));
        assert_eq!(why.short, "決められた大きさを超えました");
        assert!(why.full.contains("10 バイト"), "{}", why.full);
        assert_eq!(entries(dir.path()), Vec::<String>::new(), "nothing is kept");

        // a whole part that does not check is let go without asking
        let pin = Pin {
            sha256: Box::leak(sha256(b"pinned").into_boxed_str()),
            ..pin_of(&url, &other)
        };
        std::fs::write(part(&to), &other).unwrap();
        let asked = server.asked().len();
        let why = failed(fetch(&pin, &to, None));
        assert_eq!(why.short, "SHA-256 が一致しません");
        assert_eq!(server.asked().len(), asked, "nothing asked");
        assert_eq!(entries(dir.path()), Vec::<String>::new());
    }

    #[test]
    fn what_cannot_be_fetched_says_why_with_its_address_and_keeps_nothing() {
        let server = Server::routes(vec![
            ("/login", Route::Status(401)),
            ("/forbidden", Route::Status(403)),
        ]);
        let dir = tempfile::tempdir().unwrap();
        for (path, told) in [
            ("/gone", "ファイルがありません"),
            ("/login", "認証"),
            ("/forbidden", "認証"),
        ] {
            let url = server.url(path);
            let to = dir.path().join("a.bin");
            let why = failed(fetch(&pin_of(&url, b"anything"), &to, None));
            assert!(why.short.contains(told), "{}", why.short);
            assert!(!why.short.contains(&url), "{}", why.short);
            assert!(why.full.contains(&url), "{}", why.full);
        }
        assert_eq!(entries(dir.path()), Vec::<String>::new(), "nothing is kept");
    }

    #[test]
    fn a_publisher_failing_or_out_of_reach_may_be_asked_again() {
        let server = Server::routes(vec![("/busy", Route::Status(503))]);
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.bin");
        let url = server.url("/busy");
        let why = cut(fetch(&pin_of(&url, b"anything"), &to, None));
        assert!(why.short.contains("503"), "{}", why.short);
        let why = cut(fetch(
            &pin_of("http://127.0.0.1:9/a.bin", b"anything"),
            &to,
            None,
        ));
        assert_eq!(why.short, "配布元につながりません");
        assert!(why.full.contains("127.0.0.1:9"), "{}", why.full);
    }

    #[test]
    fn a_part_that_cannot_be_written_fails_for_good() {
        let body = body();
        let server = Server::start(vec![("/a.bin", body.clone())]);
        let url = server.url("/a.bin");
        let dir = tempfile::tempdir().unwrap();
        // its folder is a file
        let to = dir.path().join("not a folder").join("a.bin");
        std::fs::write(dir.path().join("not a folder"), b"").unwrap();
        let why = failed(fetch(&pin_of(&url, &body), &to, None));
        assert_eq!(why.short, "書き込めませんでした");
        assert!(why.full.contains("a.bin.part"), "{}", why.full);
    }

    #[test]
    fn a_fetch_asked_to_stop_at_once_asks_nothing() {
        let body = body();
        let server = Server::start(vec![("/a.bin", body.clone())]);
        let url = server.url("/a.bin");
        let pin = pin_of(&url, &body);
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.bin");
        let result = Fetcher::new()
            .unwrap()
            .fetch(&pin, &to, &AtomicBool::new(true), &mut |_| {});
        assert_eq!(result, Err(Miss::Stopped));
        assert!(!to.exists());
    }

    #[test]
    fn a_text_is_read_or_the_publisher_s_answer_told() {
        let server = Server::start(vec![("/models.yaml", b"files: {}\n".to_vec())]);
        assert_eq!(
            text(&server.url("/models.yaml")),
            Ok("files: {}\n".to_owned())
        );
        let why = text(&server.url("/gone.yaml")).unwrap_err();
        assert_eq!(why.short, "配布元が HTTP 404 を返しました");
        assert!(why.full.contains(&server.url("/gone.yaml")), "{}", why.full);
        let why = text("http://127.0.0.1:9/models.yaml").unwrap_err();
        assert_eq!(why.short, "配布元につながりません");
        assert!(why.full.contains("127.0.0.1:9"), "{}", why.full);
    }

    #[test]
    fn a_file_cut_off_is_asked_again_after_ever_longer_waits_five_times() {
        let waits: Vec<_> = (1..=6).map(backoff).collect();
        assert_eq!(
            waits,
            [2, 4, 8, 16, 30]
                .map(|seconds| Some(Duration::from_secs(seconds)))
                .into_iter()
                .chain([None])
                .collect::<Vec<_>>()
        );
        assert_eq!(backoff(0), Some(Duration::from_secs(2)));
    }

    #[test]
    fn a_file_that_came_on_before_it_was_cut_off_counts_its_tries_anew() {
        assert_eq!(tally(0, false), 1);
        assert_eq!(tally(3, false), 4);
        assert_eq!(tally(4, true), 1, "it came on");
        assert_eq!(tally(0, true), 1);
    }

    /// Fetches `pin` to `to` asking it again, doing `meanwhile` in each wait (which runs its
    /// course unless it says no): how it ended, and the waits with their tries.
    fn fetch_again(
        pin: &Pin,
        to: &Path,
        meanwhile: &mut dyn FnMut() -> bool,
    ) -> (Result<(), Miss>, Vec<(u64, u32)>) {
        let mut waits = Vec::new();
        let result = Fetcher::new().unwrap().fetch_again(
            pin,
            to,
            &AtomicBool::new(false),
            &mut |_| {},
            &mut |after, attempt, _| {
                waits.push((after.as_secs(), attempt));
                meanwhile()
            },
        );
        (result, waits)
    }

    #[test]
    fn a_fetch_asked_again_goes_on_from_its_part_until_it_is_whole() {
        let body = body();
        let server = Server::routes(vec![("/a.bin", Route::Cut(body.clone(), 300_000))]);
        let url = server.url("/a.bin");
        let pin = pin_of(&url, &body);
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.bin");
        let (result, waits) = fetch_again(&pin, &to, &mut || {
            server.route("/a.bin", Route::Body(body.clone()));
            true
        });
        assert_eq!(result, Ok(()));
        assert_eq!(waits, [(2, 1)]);
        assert_eq!(server.ranges()[1], Some("bytes=300000-".to_owned()));
        assert_eq!(std::fs::read(&to).unwrap(), body);
    }

    #[test]
    fn a_fetch_that_does_not_come_on_five_times_in_a_row_fails_for_good() {
        let body = body();
        let server = Server::routes(vec![("/a.bin", Route::Status(503))]);
        let url = server.url("/a.bin");
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.bin");
        let (result, waits) = fetch_again(&pin_of(&url, &body), &to, &mut || true);
        assert_eq!(waits, [(2, 1), (4, 2), (8, 3), (16, 4), (30, 5)]);
        let Err(Miss::Failed(why)) = result else {
            panic!("{result:?}");
        };
        assert_eq!(
            why.short,
            "配布元が HTTP 503 を返しました。5 回続けて続きを取得できませんでした"
        );
        assert!(why.full.contains(&url), "{}", why.full);

        // stopped in a wait
        let (result, waits) = fetch_again(&pin_of(&url, &body), &to, &mut || false);
        assert_eq!(result, Err(Miss::Stopped));
        assert_eq!(waits.len(), 1);

        // a refusal is not asked again
        server.route("/a.bin", Route::Status(404));
        let (result, waits) = fetch_again(&pin_of(&url, &body), &to, &mut || true);
        assert!(matches!(result, Err(Miss::Failed(_))), "{result:?}");
        assert!(waits.is_empty());
    }

    #[test]
    fn a_file_is_checked_against_its_pin_by_its_content() {
        let body = body();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.bin");
        let pin = pin_of("https://example.com/a.bin", &body);
        let stop = AtomicBool::new(false);
        let mut read = Vec::new();
        let mut checks =
            |stop: &AtomicBool| checks(&path, &pin, stop, &mut |done, of| read.push((done, of)));
        assert_eq!(checks(&stop), Ok(false), "no file");
        std::fs::write(&path, &body).unwrap();
        assert_eq!(checks(&stop), Ok(true));
        let mut other = body.clone();
        other[10] ^= 1;
        std::fs::write(&path, &other).unwrap();
        assert_eq!(checks(&stop), Ok(false), "another content");
        std::fs::write(&path, &body[1..]).unwrap();
        assert_eq!(checks(&stop), Ok(false), "another size");
        std::fs::write(&path, &body).unwrap();
        assert_eq!(checks(&AtomicBool::new(true)), Err(Halt::Stopped));
        assert!(
            read.contains(&(pin.size, pin.size)),
            "how far it is read is told: {read:?}"
        );
    }
}
