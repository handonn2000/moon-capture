//! Gets a large file over a connection that may break at any time.

use std::{
    io::{self, Read, Write},
    path::Path,
    thread,
    time::{Duration, Instant},
};

use mooncapture_core::files::append_private;
use ureq::{
    Agent,
    http::{StatusCode, header},
    tls::{RootCerts, TlsConfig},
};

use super::ModelError;

/// Give up after this many attempts in a row that brought nothing.
const ATTEMPTS: u32 = 5;

/// Wait before the second attempt. Doubles every time.
const WAIT: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 1000 });

/// A connection that is silent for this long is broken.
const SILENCE: Duration = Duration::from_secs(30);

/// Progress is reported this often.
const REPORT: Duration = Duration::from_millis(250);

pub(super) fn agent() -> Agent {
    let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build();
    let config = Agent::config_builder()
        .https_only(true)
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_connect(Some(SILENCE))
        .timeout_recv_response(Some(SILENCE))
        .timeout_per_read(Some(SILENCE));
    config.build().new_agent()
}

/// Makes `part` as long as `size`, continuing with what is there. Reports the bytes that are
/// there. The content still has to be checked.
pub(super) fn fetch(
    agent: &Agent,
    url: &str,
    part: &Path,
    size: u64,
    report: &mut dyn FnMut(u64),
) -> Result<(), ModelError> {
    let mut failures = 0;
    let mut reached = 0;
    loop {
        let (length, problem) = match resume(agent, url, part, size, report) {
            Ok(length) if length == size => return Ok(()),
            Ok(length) => (length, ModelError::Connection("it ended too early".into())),
            Err(Stop::Now(e)) => return Err(e),
            Err(Stop::Retry(length, e)) => (length, e),
        };
        failures = if length > reached { 0 } else { failures + 1 };
        reached = reached.max(length);
        if failures == ATTEMPTS {
            return Err(problem);
        }
        tracing::info!(length, failures, "download interrupted: {problem}");
        thread::sleep(WAIT * 2_u32.pow(failures));
    }
}

/// Why one attempt ended.
enum Stop {
    /// Another attempt would end in the same way.
    Now(ModelError),
    /// Another attempt may go on after this many bytes.
    Retry(u64, ModelError),
}

/// One request. Returns the length of the file after it.
fn resume(
    agent: &Agent,
    url: &str,
    part: &Path,
    size: u64,
    report: &mut dyn FnMut(u64),
) -> Result<u64, Stop> {
    let local = |source: io::Error| Stop::Now(ModelError::File { path: part.to_owned(), source });
    let mut file = append_private(part).map_err(local)?;
    let mut length = file.metadata().map_err(local)?.len();
    if length > size {
        file.set_len(0).map_err(local)?;
        length = 0;
    }
    report(length);
    if length == size {
        return Ok(length);
    }

    let mut request = agent.get(url);
    if length > 0 {
        request = request.header(header::RANGE, format!("bytes={length}-"));
    }
    let broken =
        |length, e: &dyn ToString| Stop::Retry(length, ModelError::Connection(e.to_string()));
    let mut response = request.call().map_err(|e| broken(length, &e))?;
    let refused = |status: StatusCode| ModelError::Refused(status.as_u16());
    match response.status() {
        StatusCode::PARTIAL_CONTENT if start(response.headers()) == Some(length) => {}
        // The server sends everything, or it does not agree with us about what is missing.
        status @ (StatusCode::OK
        | StatusCode::PARTIAL_CONTENT
        | StatusCode::RANGE_NOT_SATISFIABLE) => {
            file.set_len(0).map_err(local)?;
            length = 0;
            if status != StatusCode::OK {
                return Err(Stop::Retry(0, refused(status)));
            }
        }
        status
            if status.is_server_error()
                || [StatusCode::REQUEST_TIMEOUT, StatusCode::TOO_MANY_REQUESTS]
                    .contains(&status) =>
        {
            return Err(Stop::Retry(length, refused(status)));
        }
        status => return Err(Stop::Now(refused(status))),
    }

    let mut body = response.body_mut().as_reader().take(size - length);
    let mut buffer = vec![0; 64 * 1024];
    let mut reported = Instant::now();
    loop {
        let count = match body.read(&mut buffer) {
            Ok(0) => return Ok(length),
            Ok(count) => count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(broken(length, &e)),
        };
        file.write_all(&buffer[..count]).map_err(local)?;
        length += count as u64;
        if length == size || reported.elapsed() >= REPORT {
            report(length);
            reported = Instant::now();
        }
    }
}

/// First byte of an answer to a range request.
fn start(headers: &header::HeaderMap) -> Option<u64> {
    let range = headers.get(header::CONTENT_RANGE)?.to_str().ok()?;
    range.strip_prefix("bytes ")?.split('-').next()?.parse().ok()
}
