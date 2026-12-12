//! Reading bytes over HTTP with a deadline and a size limit. The calendar and
//! the update check share the transport; only the update check is strict about
//! what it sends and where it goes (`get_bytes`).

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use windows::Foundation::Uri;
use windows::Storage::Streams::{Buffer, DataReader, InputStreamOptions};
use windows::Web::Http::Filters::{
    HttpBaseProtocolFilter, HttpCacheReadBehavior, HttpCacheWriteBehavior, HttpCookieUsageBehavior,
};
use windows::Web::Http::{
    HttpClient, HttpCompletionOption, HttpMethod, HttpRequestMessage, HttpResponseMessage,
};
use windows::Win32::Foundation::{E_ABORT, E_FAIL, E_INVALIDARG};
use windows::core::{Error, HSTRING, Result};
use windows_core::Interface;
use windows_future::{
    AsyncOperationWithProgressCompletedHandler, AsyncStatus, IAsyncOperationWithProgress,
};

const READ_CHUNK_BYTES: u32 = 64 * 1024;
/// Redirects an update request follows; GitHub's release downloads need two.
const MAX_REDIRECTS: usize = 5;

/// Reads `url` for the update check: HTTPS only (plain http to a loopback
/// address in debug builds, for tests), every redirect hop checked before it
/// is requested, nothing served from or written to the HTTP cache, no cookies,
/// and no header about the user but the `user_agent`.
pub fn get_bytes(
    url: &str,
    user_agent: Option<&str>,
    timeout: Duration,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let filter = HttpBaseProtocolFilter::new()?;
    filter.SetAllowAutoRedirect(false)?;
    filter.SetAllowUI(false)?;
    filter.SetCookieUsageBehavior(HttpCookieUsageBehavior::NoCookies)?;
    let cache = filter.CacheControl()?;
    cache.SetReadBehavior(HttpCacheReadBehavior::NoCache)?;
    cache.SetWriteBehavior(HttpCacheWriteBehavior::NoCache)?;
    let client = HttpClient::Create(&filter.cast::<windows::Web::Http::Filters::IHttpFilter>()?)?;

    let mut uri = checked_uri(&HSTRING::from(url))?;
    for _ in 0..=MAX_REDIRECTS {
        let request = HttpRequestMessage::Create(&HttpMethod::Get()?, &uri)?;
        if let Some(agent) = user_agent {
            request
                .Headers()?
                .TryAppendWithoutValidation(&HSTRING::from("User-Agent"), &HSTRING::from(agent))?;
        }
        let response = send(&client, &request, deadline)?;
        // What was really asked for, checked once more on the way back.
        checked_uri(&response.RequestMessage()?.RequestUri()?.AbsoluteUri()?)?;
        let status = response.StatusCode()?.0;
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let location = response.Headers()?.Lookup(&HSTRING::from("Location"))?;
            uri = checked_uri(
                &Uri::CreateWithRelativeUri(&uri.AbsoluteUri()?, &location)?.AbsoluteUri()?,
            )?;
            continue;
        }
        return read_success(&response, deadline, max_bytes);
    }
    Err(Error::new(E_FAIL, "too many redirects"))
}

fn checked_uri(text: &HSTRING) -> Result<Uri> {
    let uri = Uri::CreateUri(text)?;
    let scheme = uri.SchemeName()?.to_string();
    let host = uri.Host()?.to_string();
    if allowed(&scheme, &host, cfg!(debug_assertions)) {
        Ok(uri)
    } else {
        Err(Error::new(E_INVALIDARG, "address not allowed"))
    }
}

/// HTTPS anywhere; plain http only in debug builds and only to a loopback
/// address. The host comes from the parsed address, never from its text.
fn allowed(scheme: &str, host: &str, debug: bool) -> bool {
    scheme.eq_ignore_ascii_case("https")
        || (debug
            && scheme.eq_ignore_ascii_case("http")
            && matches!(host, "127.0.0.1" | "[::1]" | "::1"))
}

/// Sends a request and waits for the response headers.
pub fn send(
    client: &HttpClient,
    request: &HttpRequestMessage,
    deadline: Instant,
) -> Result<HttpResponseMessage> {
    let op =
        client.SendRequestWithOptionAsync(request, HttpCompletionOption::ResponseHeadersRead)?;
    wait_with_progress(&op, deadline)
}

fn read_success(
    response: &HttpResponseMessage,
    deadline: Instant,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    if !response.IsSuccessStatusCode()? {
        return Err(Error::new(E_FAIL, "http status error"));
    }
    read_body(response, deadline, max_bytes)
}

/// Reads the body of a response, failing when it is longer than `max_bytes`.
pub fn read_body(
    response: &HttpResponseMessage,
    deadline: Instant,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    let content = response.Content()?;
    let mut known_len = 0_u64;
    if content.TryComputeLength(&mut known_len).unwrap_or(false) && known_len > max_bytes as u64 {
        return Err(Error::new(E_FAIL, "payload exceeds size limit"));
    }

    let stream_op = content.ReadAsInputStreamAsync()?;
    let stream = wait_with_progress(&stream_op, deadline)?;
    let mut bytes = Vec::new();
    let buffer = Buffer::Create(READ_CHUNK_BYTES)?;
    loop {
        if Instant::now() >= deadline {
            return Err(Error::new(E_ABORT, "download timed out"));
        }
        let read_op = stream.ReadAsync(&buffer, READ_CHUNK_BYTES, InputStreamOptions::Partial)?;
        let filled = wait_with_progress(&read_op, deadline)?;
        let len = filled.Length()? as usize;
        if len == 0 {
            break;
        }
        if bytes.len().saturating_add(len) > max_bytes {
            return Err(Error::new(E_FAIL, "payload exceeds size limit"));
        }
        let reader = DataReader::FromBuffer(&filled)?;
        let mut chunk = vec![0_u8; len];
        reader.ReadBytes(&mut chunk)?;
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn wait_with_progress<T, P>(op: &IAsyncOperationWithProgress<T, P>, deadline: Instant) -> Result<T>
where
    T: windows_core::RuntimeType + 'static,
    P: windows_core::RuntimeType + 'static,
{
    let state = Arc::new((Mutex::new(false), Condvar::new()));
    let signal = state.clone();
    let handler = AsyncOperationWithProgressCompletedHandler::new(move |_, _| {
        let (lock, cvar) = &*signal;
        if let Ok(mut done) = lock.lock() {
            *done = true;
            cvar.notify_all();
        }
        Ok(())
    });
    op.SetCompleted(&handler)?;

    let (lock, cvar) = &*state;
    let mut done = lock
        .lock()
        .map_err(|_| Error::new(E_FAIL, "wait lock poisoned"))?;
    while !*done {
        if op.Status()? != AsyncStatus::Started {
            break;
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            drop(done);
            let _ = op.Cancel();
            return Err(Error::new(E_ABORT, "download timed out"));
        };
        if remaining.is_zero() {
            drop(done);
            let _ = op.Cancel();
            return Err(Error::new(E_ABORT, "download timed out"));
        }
        let (guard, result) = cvar
            .wait_timeout(done, remaining)
            .map_err(|_| Error::new(E_FAIL, "wait lock poisoned"))?;
        done = guard;
        if result.timed_out() && !*done && op.Status()? == AsyncStatus::Started {
            drop(done);
            let _ = op.Cancel();
            return Err(Error::new(E_ABORT, "download timed out"));
        }
    }
    drop(done);
    op.GetResults()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::update::test_server::{ok, redirect, serve};

    const TEST_TIMEOUT: Duration = Duration::from_secs(5);

    #[test]
    fn only_https_leaves_the_computer() {
        for debug in [false, true] {
            assert!(allowed("https", "github.com", debug));
            assert!(allowed("HTTPS", "127.0.0.1", debug));
            for host in ["github.com", "192.168.1.1", "127.0.0.1.example.com"] {
                assert!(!allowed("http", host, debug), "{host} {debug}");
            }
            for scheme in ["ftp", "file", "webcal", ""] {
                assert!(!allowed(scheme, "127.0.0.1", debug), "{scheme} {debug}");
            }
        }
        for host in ["127.0.0.1", "[::1]", "::1"] {
            assert!(allowed("http", host, true), "{host}");
            assert!(!allowed("http", host, false), "{host}");
        }
    }

    #[test]
    fn sends_the_user_agent_and_nothing_about_the_user() {
        let mut first = b"HTTP/1.1 200 OK\r\nSet-Cookie: who=me; Max-Age=600\r\n".to_vec();
        first.extend_from_slice(b"Cache-Control: max-age=600\r\nContent-Length: 3\r\n");
        first.extend_from_slice(b"Connection: close\r\n\r\none");
        let server = serve(vec![("/a", first)]);
        let url = format!("{}a", server.base_url);
        for _ in 0..2 {
            assert_eq!(
                get_bytes(&url, Some("Islora/9.9.9"), TEST_TIMEOUT, 16).unwrap(),
                b"one"
            );
            // A second request that reaches the server was not served from a cache.
            let request = server
                .requests
                .recv_timeout(TEST_TIMEOUT)
                .unwrap()
                .to_ascii_lowercase();
            assert!(
                request.contains("\r\nuser-agent: islora/9.9.9\r\n"),
                "{request}"
            );
            for header in ["cookie:", "accept-language:", "referer:", "authorization:"] {
                assert!(!request.contains(header), "{request}");
            }
        }
    }

    #[test]
    fn follows_redirects_but_not_to_a_refused_address() {
        let target = serve(vec![("/a", ok(b"moved"))]);
        let elsewhere = target.base_url.replace("127.0.0.1", "localhost");
        let server = serve(vec![
            ("/relative", redirect("/final")),
            ("/final", ok(b"here")),
            ("/away", redirect(&format!("{elsewhere}a"))),
            ("/loop", redirect("/loop")),
            // A 3xx that is not a redirect to follow, though it names a place.
            (
                "/proxy",
                b"HTTP/1.1 305 Use Proxy\r\nLocation: /final\r\nContent-Length: 0\r\n\r\n".to_vec(),
            ),
        ]);
        let get = |path: &str| {
            get_bytes(
                &format!("{}{path}", server.base_url),
                None,
                TEST_TIMEOUT,
                16,
            )
        };
        assert_eq!(get("relative").unwrap(), b"here");
        // `localhost` is a name, not a loopback address, so plain http is refused.
        assert!(get("away").is_err());
        assert!(target.requests.try_recv().is_err());
        assert!(get("loop").is_err());
        assert!(get("proxy").is_err());
    }

    #[test]
    fn is_bounded_in_size_and_time() {
        let mut unannounced = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec();
        unannounced.extend_from_slice(&[b'x'; 100]);
        let server = serve(vec![("/big", ok(&[b'x'; 100])), ("/stream", unannounced)]);
        for path in ["big", "stream"] {
            let url = format!("{}{path}", server.base_url);
            assert_eq!(get_bytes(&url, None, TEST_TIMEOUT, 100).unwrap().len(), 100);
            assert!(get_bytes(&url, None, TEST_TIMEOUT, 99).is_err(), "{path}");
        }

        // Accepted by the system, never answered.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", silent.local_addr().unwrap());
        let started = std::time::Instant::now();
        assert!(get_bytes(&url, None, Duration::from_millis(250), 16).is_err());
        assert!(started.elapsed() < Duration::from_secs(3));
    }
}
