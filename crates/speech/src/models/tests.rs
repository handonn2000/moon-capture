//! Downloads from a small server on this machine that misbehaves on request.

use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};

use super::*;

/// How the server treats one request.
#[derive(Clone, Copy)]
enum Answer {
    /// As it should.
    Good,
    /// Breaks the connection after this many bytes.
    Cut(usize),
    /// Sends the whole file, whatever was asked for.
    Whole,
    /// Sends no file.
    Status(u16),
}
use Answer::{Cut, Good, Status, Whole};

/// Answers one request after the other. Returns the address and where each request started.
fn serve(content: &[u8], answers: &[Answer]) -> (String, mpsc::Receiver<usize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    let (content, answers) = (content.to_vec(), answers.to_vec());
    let (sender, starts) = mpsc::channel();
    std::thread::spawn(move || {
        for answer in answers {
            let (stream, _) = listener.accept().unwrap();
            let _ = sender.send(respond(stream, &content, answer));
        }
    });
    (host, starts)
}

fn respond(mut stream: TcpStream, content: &[u8], answer: Answer) -> usize {
    let mut start = 0;
    for line in BufReader::new(&stream).lines().map_while(Result::ok) {
        let line = line.to_ascii_lowercase();
        if let Some(range) = line.strip_prefix("range: bytes=") {
            start = range.trim_end_matches('-').parse().unwrap();
        }
        if line.is_empty() {
            break;
        }
    }
    let (status, from, length) = match answer {
        Status(status) => (status, content.len(), 0),
        Whole => (200, 0, content.len()),
        Good if start == 0 => (200, 0, content.len()),
        Good => (206, start, content.len()),
        Cut(length) => (if start == 0 { 200 } else { 206 }, start, length),
    };
    let rest = &content[from..];
    let size = content.len();
    let head = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{size}/{size}\r\nConnection: close\r\n\r\n",
        rest.len(),
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&rest[..length.min(rest.len())]);
    start
}

fn content() -> Vec<u8> {
    (0..300_000_u32).flat_map(|i| i.wrapping_mul(i).to_le_bytes()).collect()
}

fn asset(content: &[u8]) -> Asset {
    let hash: String = Sha256::digest(content).iter().map(|b| format!("{b:02x}")).collect();
    let (repository, revision, file) = ("me/models", "abc", "model.bin");
    Asset { repository, revision, file, size: content.len() as u64, sha256: hash.leak() }
}

fn models(dir: &Path, host: String) -> Models {
    let config = Agent::config_builder().proxy(None).http_status_as_error(false).build();
    Models { dir: dir.to_owned(), host, agent: config.new_agent() }
}

#[test]
fn a_broken_download_goes_on_where_it_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let content = content();
    let asset = asset(&content);
    let answers = [Cut(500_000), Status(503), Cut(0), Cut(400_000), Good];
    let (host, starts) = serve(&content, &answers);
    let models = models(dir.path(), host);

    let mut reports = Vec::new();
    models.get(&asset, &mut |bytes| reports.push(bytes)).unwrap();
    assert_eq!(starts.iter().collect::<Vec<_>>(), [0, 500_000, 500_000, 500_000, 900_000]);
    assert_eq!(fs::read(models.path(&asset)).unwrap(), content);
    assert!(models.has(&asset) && !models.part(&asset).exists());
    assert!(reports.is_sorted() && reports.last() == Some(&asset.size), "{reports:?}");
    // The server is gone, but nothing is missing.
    models.get(&asset, &mut |_| {}).unwrap();
}

#[test]
fn a_new_process_goes_on_too() {
    let dir = tempfile::tempdir().unwrap();
    let content = content();
    let asset = asset(&content);
    let (host, starts) = serve(&content, &[Good]);
    let models = models(dir.path(), host);
    fs::write(models.part(&asset), &content[..1_000]).unwrap();
    models.get(&asset, &mut |_| {}).unwrap();
    assert_eq!(starts.recv(), Ok(1_000));
    assert_eq!(fs::read(models.path(&asset)).unwrap(), content);
}

#[test]
fn a_server_without_ranges_starts_again() {
    let dir = tempfile::tempdir().unwrap();
    let content = content();
    let asset = asset(&content);
    let (host, _starts) = serve(&content, &[Cut(700_000), Whole]);
    let models = models(dir.path(), host);
    models.get(&asset, &mut |_| {}).unwrap();
    assert_eq!(fs::read(models.path(&asset)).unwrap(), content);
}

#[test]
fn wrong_content_is_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let mut content = content();
    let asset = asset(&content);
    content[12_345] ^= 1;
    let (host, _starts) = serve(&content, &[Good]);
    let models = models(dir.path(), host);
    let result = models.get(&asset, &mut |_| {});
    assert!(matches!(result, Err(ModelError::WrongContent(name)) if name == "model.bin"));
    assert!(!models.has(&asset) && !models.part(&asset).exists());
}

#[test]
fn gives_up_when_nothing_helps() {
    let dir = tempfile::tempdir().unwrap();
    let asset = asset(&content());
    let (host, starts) =
        serve(&[], &[Status(404), Status(500), Status(500), Cut(0), Cut(0), Cut(0)]);
    let models = models(dir.path(), host);
    let result = models.get(&asset, &mut |_| {});
    assert!(matches!(result, Err(ModelError::Refused(404))), "{result:?}");
    let result = models.get(&asset, &mut |_| {});
    assert!(matches!(result, Err(ModelError::Connection(_))), "{result:?}");
    assert_eq!(starts.iter().count(), 6);
}

#[test]
fn shared_files_stay_while_they_are_needed() {
    let dir = tempfile::tempdir().unwrap();
    let models = models(dir.path(), String::new());
    let fake = |asset: &Asset| {
        File::create(models.path(asset)).unwrap().set_len(asset.size).unwrap();
    };
    assert_eq!(models.missing(Model::Compact), Models::size(Model::Compact));
    Model::ALL.iter().flat_map(|m| Parts::of(*m).all()).for_each(|asset| fake(&asset));
    assert_eq!(models.missing(Model::Compact), 0);
    assert!(models.find(Model::Accurate).is_some());

    models.remove(Model::Accurate).unwrap();
    assert!(models.find(Model::Accurate).is_none() && models.find(Model::Compact).is_some());
    models.remove(Model::Compact).unwrap();
    assert!(models.find(Model::Compact).is_none() && models.find(Model::Tiny).is_some());
    models.remove(Model::Tiny).unwrap();
    let left = fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name());
    assert_eq!(left.collect::<Vec<_>>(), ["models.lock"]);
}

#[test]
fn damaged_files_are_found() {
    let dir = tempfile::tempdir().unwrap();
    let models = models(dir.path(), String::new());
    let detector = Parts::of(Model::Compact).detector;
    File::create(models.path(&detector)).unwrap().set_len(detector.size).unwrap();
    assert!(models.has(&detector), "the size is right");
    assert_eq!(models.verify(Model::Compact).unwrap(), [detector.file]);
    assert!(!models.has(&detector));
}

#[test]
fn one_process_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let models = models(dir.path(), String::new());
    let lock = models.lock().unwrap();
    assert!(matches!(models.remove(Model::Compact), Err(ModelError::Busy)));
    drop(lock);
    models.remove(Model::Compact).unwrap();
}
