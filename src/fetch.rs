//! Fetching a file from where it is published, checked against its pin: its size and its
//! SHA-256. It comes into a part beside its place (`<name>.part`) and takes its place once it
//! checks, so a file in its place is always whole. A fetch that is stopped, cut off or ended
//! with the launcher leaves its part, and the next one goes on from where the part ends; a part
//! that turns out not to check is let go.

use std::{
    fs::{File, OpenOptions},
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use sha2::{Digest as _, Sha256};

use crate::machine::Halt;

/// The browser's name the launcher fetches with: a CDN may refuse a name it does not know.
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";

/// How often the progress is told: every so many bytes.
const TELL_EVERY: u64 = 256 * 1024;

/// What is read or written at a time.
const CHUNK: usize = 256 * 1024;

/// A file as it is pinned: where it is fetched from, its SHA-256 and its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pin<'a> {
    pub url: &'a str,
    pub sha256: &'a str,
    pub size: u64,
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
        _ => Answer::Refused(format!("配布元が HTTP {status} を返しました")),
    }
}

/// The client the launcher fetches with.
fn client() -> Result<reqwest::blocking::Client, String> {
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
/// Why it could not be read: the publisher's answer, or what cut it off.
pub fn text(url: &str) -> Result<String, String> {
    let response = client()?.get(url).send().map_err(|error| whole(&error))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("HTTP {status}"));
    }
    response.text().map_err(|error| whole(&error))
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
    /// the bytes there are of all. Setting `stop` stops it, leaving the part.
    ///
    /// # Errors
    ///
    /// When it is stopped, or the file cannot be fetched or does not check.
    pub fn fetch(
        &self,
        pin: &Pin,
        to: &Path,
        stop: &AtomicBool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), Halt> {
        let part = part(to);
        let at = |error: &dyn std::fmt::Display| Halt::Failed(format!("{}: {error}", pin.url));
        let mut from = std::fs::metadata(&part).map_or(0, |meta| meta.len());
        if from > pin.size {
            from = 0;
        }
        // what the part holds already is checked along with what comes
        let mut digest = if from > 0 {
            let held = File::open(&part).map_err(|error| at(&error))?;
            digest(held, from, stop, &mut |_| {})?
        } else {
            Sha256::new()
        };
        if from < pin.size {
            let mut response = self.ask(pin, from, &at)?;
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
                    response = self.ask(pin, 0, &at)?;
                    if let Answer::Refused(why) =
                        answer(response.status().as_u16(), None, 0, pin.size)
                    {
                        return Err(at(&why));
                    }
                }
                Answer::Refused(why) => return Err(at(&why)),
            }
            let mut file = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(&part)
                .map_err(|error| at(&error))?;
            file.set_len(from).map_err(|error| at(&error))?;
            file.seek_end(from).map_err(|error| at(&error))?;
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
            return Err(at(&format!(
                "SHA-256 が一致しません（{sha256}。決められた物は {}）",
                pin.sha256
            )));
        }
        std::fs::rename(&part, to).map_err(|error| at(&error))
    }

    /// Asks for the bytes of `pin` from `from` on.
    fn ask(
        &self,
        pin: &Pin,
        from: u64,
        at: &dyn Fn(&dyn std::fmt::Display) -> Halt,
    ) -> Result<reqwest::blocking::Response, Halt> {
        let mut request = self.client.get(pin.url);
        if from > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={from}-"));
        }
        request.send().map_err(|error| at(&whole(&error)))
    }
}

/// Moving a file's cursor to its end.
trait SeekEnd {
    fn seek_end(&mut self, at: u64) -> std::io::Result<()>;
}

impl SeekEnd for File {
    fn seek_end(&mut self, at: u64) -> std::io::Result<()> {
        use std::io::{Seek as _, SeekFrom};
        self.seek(SeekFrom::Start(at)).map(|_| ())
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
    progress: &mut dyn FnMut(u64, u64),
    part: &Path,
) -> Result<(), Halt> {
    let at = |error: &dyn std::fmt::Display| Halt::Failed(format!("{}: {error}", pin.url));
    let cut = |done: u64, why: &dyn std::fmt::Display| {
        at(&format!(
            "途中で切れました（{done} / {} バイト）: {why}",
            pin.size
        ))
    };
    let mut buffer = vec![0; CHUNK];
    let (mut done, mut told) = (from, from);
    progress(done, pin.size);
    while done < pin.size {
        if stop.load(Ordering::Relaxed) {
            return Err(Halt::Stopped);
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
            .map_err(|error| at(&format!("{}: {error}", part.display())))?;
        done += read as u64;
        if done - told >= TELL_EVERY || done == pin.size {
            progress(done, pin.size);
            told = done;
        }
    }
    file.sync_all().map_err(|error| at(&error))?;
    // what would come beyond its size is another file than the one pinned
    let mut more = [0; 1];
    if matches!(response.read(&mut more), Ok(read) if read > 0) {
        let _ = std::fs::remove_file(part);
        return Err(at(&format!(
            "決められた大きさ（{} バイト）を超えました",
            pin.size
        )));
    }
    Ok(())
}

/// Whether the file at `path` is the one of `pin`, reading it all; `stop` stops the reading.
///
/// # Errors
///
/// When it is stopped.
pub fn checks(path: &Path, pin: &Pin, stop: &AtomicBool) -> Result<bool, Halt> {
    let Ok(file) = File::open(path) else {
        return Ok(false);
    };
    if file.metadata().map(|meta| meta.len()).ok() != Some(pin.size) {
        return Ok(false);
    }
    match digest(file, pin.size, stop, &mut |_| {}) {
        Ok(digest) => Ok(hex(&digest.finalize()) == pin.sha256),
        Err(Halt::Stopped) => Err(Halt::Stopped),
        Err(Halt::Failed(_)) => Ok(false),
    }
}

/// The SHA-256 of the first `length` bytes of `file`, telling `progress` how many are read.
fn digest(
    mut file: File,
    length: u64,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<Sha256, Halt> {
    let mut digest = Sha256::new();
    let mut buffer = vec![0; CHUNK];
    let mut done = 0;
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
        progress(done);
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
        result: Result<(), Halt>,
        told: Vec<(u64, u64)>,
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
        let mut told = Vec::new();
        let result = Fetcher::new()
            .unwrap()
            .fetch(pin, to, &stop, &mut |done, of| {
                told.push((done, of));
                if stop_after.is_some_and(|after| done >= after) {
                    stop.store(true, Ordering::Relaxed);
                }
            });
        Fetched { result, told }
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn failed(fetched: Fetched) -> String {
        match fetched.result {
            Err(Halt::Failed(why)) => why,
            other => panic!("not failed: {other:?}"),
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
        assert!(why(503).contains("503"), "{}", why(503));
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
        assert_eq!(stopped.result, Err(Halt::Stopped));
        assert_eq!(entries(dir.path()), ["a.bin.part"], "not in its place");
        let kept = std::fs::metadata(part(&to)).unwrap().len();
        assert!(kept >= TELL_EVERY && kept < pin.size, "{kept}");

        let again = fetch(&pin, &to, None);
        assert_eq!(again.result, Ok(()));
        assert_eq!(std::fs::read(&to).unwrap(), body);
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
        let why = failed(fetch(&pin, &to, None));
        assert!(why.contains("途中で切れました"), "{why}");
        assert!(why.contains(&url), "{why}");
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
        let why = failed(fetch(&short, &to, None));
        assert!(why.contains("途中で切れました"), "{why}");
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
        assert!(why.contains("SHA-256"), "{why}");
        assert!(why.contains(&url), "{why}");
        assert_eq!(entries(dir.path()), Vec::<String>::new(), "nothing is kept");

        // more than its size
        let pin = pin_of(&url, &other[..10]);
        let why = failed(fetch(&pin, &to, None));
        assert!(why.contains("大きさ"), "{why}");
        assert_eq!(entries(dir.path()), Vec::<String>::new(), "nothing is kept");

        // a whole part that does not check is let go without asking
        let pin = Pin {
            sha256: Box::leak(sha256(b"pinned").into_boxed_str()),
            ..pin_of(&url, &other)
        };
        std::fs::write(part(&to), &other).unwrap();
        let asked = server.asked().len();
        let why = failed(fetch(&pin, &to, None));
        assert!(why.contains("SHA-256"), "{why}");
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
            assert!(why.contains(told), "{why}");
            assert!(why.contains(&url), "{why}");
        }
        assert_eq!(entries(dir.path()), Vec::<String>::new(), "nothing is kept");
    }

    #[test]
    fn a_fetch_asked_to_stop_at_once_asks_nothing() {
        let body = body();
        let server = Server::start(vec![("/a.bin", body.clone())]);
        let url = server.url("/a.bin");
        let pin = pin_of(&url, &body);
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.bin");
        let result =
            Fetcher::new()
                .unwrap()
                .fetch(&pin, &to, &AtomicBool::new(true), &mut |_, _| {});
        assert_eq!(result, Err(Halt::Stopped));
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
        assert!(why.contains("404"), "{why}");
        let why = text("http://127.0.0.1:9/models.yaml").unwrap_err();
        assert!(!why.is_empty());
    }

    #[test]
    fn a_file_is_checked_against_its_pin_by_its_content() {
        let body = body();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.bin");
        let pin = pin_of("https://example.com/a.bin", &body);
        let stop = AtomicBool::new(false);
        assert_eq!(checks(&path, &pin, &stop), Ok(false), "no file");
        std::fs::write(&path, &body).unwrap();
        assert_eq!(checks(&path, &pin, &stop), Ok(true));
        let mut other = body.clone();
        other[10] ^= 1;
        std::fs::write(&path, &other).unwrap();
        assert_eq!(checks(&path, &pin, &stop), Ok(false), "another content");
        std::fs::write(&path, &body[1..]).unwrap();
        assert_eq!(checks(&path, &pin, &stop), Ok(false), "another size");
        std::fs::write(&path, &body).unwrap();
        assert_eq!(
            checks(&path, &pin, &AtomicBool::new(true)),
            Err(Halt::Stopped)
        );
    }
}
