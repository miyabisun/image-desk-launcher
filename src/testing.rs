//! A web server on this machine for the tests: it serves what it is given at each path, a range
//! of it when asked, a redirect, a refusal or a body it cuts off, answers 404 for others, and
//! writes down what is asked of it. And whether a process the tests started is still there.

use std::{
    collections::HashMap,
    io::{BufRead as _, BufReader, Write as _},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
};

#[cfg(unix)]
use crate::comfyui::pins::{Archive, Kind};

/// What the server answers at a path.
#[derive(Debug, Clone)]
pub enum Route {
    /// The body, or the range of it asked for.
    Body(Vec<u8>),
    /// The whole body, whatever range is asked for.
    Whole(Vec<u8>),
    /// The whole body is announced, and the connection closed after so many bytes of it.
    Cut(Vec<u8>, usize),
    /// The body, or the range of it asked for, announced whole and cut off after so many bytes
    /// of it: each request gets that much further.
    Trickle(Vec<u8>, usize),
    /// A redirect to another path of the server.
    Moved(String),
    /// A refusal of this status.
    Status(u16),
}

/// A request: its path and the range it asked for.
type Asked = (String, Option<String>);

pub struct Server {
    base: String,
    routes: Arc<Mutex<HashMap<String, Route>>>,
    asked: Arc<Mutex<Vec<Asked>>>,
}

impl Server {
    /// Serves `files` by their paths ("/uv.zip").
    pub fn start(files: Vec<(&str, Vec<u8>)>) -> Self {
        Self::routes(
            files
                .into_iter()
                .map(|(path, body)| (path, Route::Body(body)))
                .collect(),
        )
    }

    /// Answers at each path as its route says.
    pub fn routes(routes: Vec<(&str, Route)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let routes = Arc::new(Mutex::new(
            routes
                .into_iter()
                .map(|(path, route)| (path.to_owned(), route))
                .collect::<HashMap<_, _>>(),
        ));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (served, log) = (Arc::clone(&routes), Arc::clone(&asked));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (routes, log) = (Arc::clone(&served), Arc::clone(&log));
                std::thread::spawn(move || answer(stream, &routes, &log));
            }
        });
        Self {
            base,
            routes,
            asked,
        }
    }

    /// Answers at `path` as `route` says from now on.
    pub fn route(&self, path: &str, route: Route) {
        self.routes.lock().unwrap().insert(path.to_owned(), route);
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    /// An archive served at `path`, pinned to `body`: for the tests of the install, which run on
    /// Unix alone.
    #[cfg(unix)]
    pub fn archive(&self, path: &str, body: &[u8], kind: Kind) -> Archive {
        Archive {
            url: Box::leak(self.url(path).into_boxed_str()),
            sha256: Box::leak(sha256(body).into_boxed_str()),
            size: body.len() as u64,
            kind,
        }
    }

    /// The paths asked for so far.
    pub fn asked(&self) -> Vec<String> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .map(|(path, _)| path.clone())
            .collect()
    }

    /// The ranges asked for so far (`bytes=400-`), none for a request of all.
    pub fn ranges(&self) -> Vec<Option<String>> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .map(|(_, range)| range.clone())
            .collect()
    }
}

pub fn sha256(body: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    crate::fetch::hex(&Sha256::digest(body))
}

fn answer(stream: TcpStream, routes: &Mutex<HashMap<String, Route>>, asked: &Mutex<Vec<Asked>>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request = String::new();
    if reader.read_line(&mut request).is_err() {
        return;
    }
    // the headers, up to the empty line
    let mut range = None;
    let mut line = String::new();
    while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("range")
        {
            range = Some(value.trim().to_owned());
        }
        line.clear();
    }
    let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
    asked.lock().unwrap().push((path.clone(), range.clone()));
    let route = routes.lock().unwrap().get(&path).cloned();
    let mut stream = stream;
    let from = range
        .as_deref()
        .and_then(|range| range.strip_prefix("bytes="))
        .and_then(|range| range.strip_suffix('-'))
        .and_then(|from| from.parse::<usize>().ok());
    let (head, body): (String, &[u8]) = match &route {
        None => (status(404, 8), b"not here"),
        Some(Route::Status(code)) => (status(*code, 2), b"no"),
        Some(Route::Moved(to)) => (
            format!(
                "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            ),
            b"",
        ),
        Some(Route::Body(body)) => match from {
            Some(from) if from >= body.len() => (status(416, 0), b""),
            Some(from) => (
                format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len() - 1,
                    body.len(),
                    body.len() - from
                ),
                &body[from..],
            ),
            None => (status(200, body.len()), body),
        },
        Some(Route::Whole(body)) => (status(200, body.len()), body),
        Some(Route::Cut(body, after)) => (status(200, body.len()), &body[..*after]),
        Some(Route::Trickle(body, step)) => {
            let from = from.unwrap_or(0).min(body.len());
            let to = (from + step).min(body.len());
            let head = if from == 0 {
                status(200, body.len())
            } else {
                format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len() - 1,
                    body.len(),
                    body.len() - from
                )
            };
            (head, &body[from..to])
        }
    };
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

fn status(code: u16, length: usize) -> String {
    let reason = match code {
        200 => "OK",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        416 => "Range Not Satisfiable",
        503 => "Service Unavailable",
        _ => "Status",
    };
    format!("HTTP/1.1 {code} {reason}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n")
}

/// A zip of `files` (path, content), stored.
pub fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    use zip::write::SimpleFileOptions;

    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (path, content) in files {
        let options = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .unix_permissions(0o644);
        if path.ends_with('/') {
            writer.add_directory(*path, options).unwrap();
        } else {
            writer.start_file(*path, options).unwrap();
            writer.write_all(content).unwrap();
        }
    }
    writer.finish().unwrap().into_inner()
}

/// A gzipped tar of `files` (path, content, mode).
pub fn tar_gz(files: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut builder = tar::Builder::new(encoder);
    for (path, content, mode) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(content.len() as u64);
        header.set_mode(*mode);
        header.set_cksum();
        builder.append_data(&mut header, path, *content).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

/// Whether the process `pid` runs: one that has ended is not, though its parent has not reaped
/// it yet (a zombie, which a busy machine may leave a while).
#[cfg(unix)]
pub fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    if unsafe { libc::kill(pid, 0) } != 0 {
        return false;
    }
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .map_or(true, |stat| state(&stat) != Some('Z'))
}

/// The state of a process in its line of `/proc/<pid>/stat`: the letter after its name, which
/// is in parentheses and may hold any.
fn state(stat: &str) -> Option<char> {
    let (_, after) = stat.rsplit_once(')')?;
    after.trim_start().chars().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_of_a_process_follows_its_name_whatever_the_name_holds() {
        assert_eq!(state("1234 (sleep) S 1 1234 1234 0 -1"), Some('S'));
        assert_eq!(state("77 (a) b (Z) c) Z 1 77"), Some('Z'));
        assert_eq!(state("garbled"), None);
        assert_eq!(state("5 (x)"), None);
    }
}
