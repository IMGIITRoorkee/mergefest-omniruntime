//! Outbound HTTP requests: origin allowlists, SSRF/loopback guards, redirects, limits,
//! and wall-clock deadline enforcement ? all tested offline against local TcpListeners.

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use omnirt_bundle::Bundle;
use omnirt_host::{Storage, status};
use omnirt_manifest::{Capability, Origin};
use omnirt_runtime::{LimitExceeded, LoadError, RunError, RunOptions};

use crate::support::{Logs, load};

fn bundle_from_wat(manifest_extra: &str, wat_src: &str) -> Bundle {
    let manifest = format!(
        "manifest_version = 1\n\n[app]\nname = \"net_test\"\nversion = \"0.1.0\"\n\n[execution]\nentry = \"app.wasm\"\n\n{manifest_extra}"
    );
    let wasm = wat::parse_str(wat_src).expect("valid WAT");
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("app.toml"), manifest).unwrap();
    std::fs::write(dir.path().join("app.wasm"), wasm).unwrap();
    Bundle::from_dir(dir.path()).expect("valid bundle")
}

/// Builds a tiny Wasm module that performs `count` HTTP requests with the given
/// `method`, `url`, `headers`, and `body`, logging `"status:<code_i32>"` for each call.
/// If `log_response` is true and the last call returned `>= 0`, it also exercises
/// grow-on-retry reads for `http_response_headers` and `http_response_body` and logs them.
fn http_wat(
    method: &str,
    url: &str,
    headers: &str,
    body: &str,
    count: usize,
    log_response: bool,
) -> String {
    fn escape_wat(s: &str) -> String {
        let mut out = String::new();
        for b in s.as_bytes() {
            out.push_str(&format!("\\{:02x}", b));
        }
        out
    }

    let m_off = 0usize;
    let m_len = method.len();
    let u_off = m_off + m_len;
    let u_len = url.len();
    let h_off = u_off + u_len;
    let h_len = headers.len();
    let b_off = h_off + h_len;
    let b_len = body.len();
    // Put scratch buffers safely after the data segment (page 1 starts at 65536; data fits in first 16 KiB).
    let scratch_off = 16384usize;
    let num_buf = 16000usize;

    let read_resp = if log_response {
        format!(
            r#"
        (if (i32.ge_s (local.get $code) (i32.const 0))
          (then
            ;; First ask with a tiny 2-byte buffer to exercise grow-on-retry.
            (local.set $len (call $http_response_headers (i32.const {scratch_off}) (i32.const 2)))
            (local.set $len (call $http_response_headers (i32.const {scratch_off}) (local.get $len)))
            (call $log (i32.const {scratch_off}) (local.get $len))

            (local.set $len (call $http_response_body (i32.const {scratch_off}) (i32.const 2)))
            (local.set $len (call $http_response_body (i32.const {scratch_off}) (local.get $len)))
            (call $log (i32.const {scratch_off}) (local.get $len))
          )
        )"#
        )
    } else {
        String::new()
    };

    format!(
        r#"(module
  (import "omnirt" "log" (func $log (param i32 i32)))
  (import "omnirt" "http_request" (func $http_request (param i32 i32 i32 i32 i32 i32 i32 i32) (result i32)))
  (import "omnirt" "http_response_headers" (func $http_response_headers (param i32 i32) (result i32)))
  (import "omnirt" "http_response_body" (func $http_response_body (param i32 i32) (result i32)))
  (memory (export "memory") 2)
  (data (i32.const {m_off}) "{m_esc}")
  (data (i32.const {u_off}) "{u_esc}")
  (data (i32.const {h_off}) "{h_esc}")
  (data (i32.const {b_off}) "{b_esc}")

  ;; Formats a signed i32 as decimal ASCII and logs it.
  (func $log_i32 (param $n i32)
    (local $pos i32)
    (local $neg i32)
    (local $val i32)
    (local.set $pos (i32.const {num_end}))
    (if (i32.lt_s (local.get $n) (i32.const 0))
      (then
        (local.set $neg (i32.const 1))
        (local.set $val (i32.sub (i32.const 0) (local.get $n)))
      )
      (else
        (local.set $val (local.get $n))
      )
    )
    (if (i32.eq (local.get $val) (i32.const 0))
      (then
        (local.set $pos (i32.sub (local.get $pos) (i32.const 1)))
        (i32.store8 (local.get $pos) (i32.const 48))
      )
      (else
        (block $done
          (loop $digits
            (br_if $done (i32.eq (local.get $val) (i32.const 0)))
            (local.set $pos (i32.sub (local.get $pos) (i32.const 1)))
            (i32.store8 (local.get $pos) (i32.add (i32.const 48) (i32.rem_u (local.get $val) (i32.const 10))))
            (local.set $val (i32.div_u (local.get $val) (i32.const 10)))
            (br $digits)
          )
        )
      )
    )
    (if (local.get $neg)
      (then
        (local.set $pos (i32.sub (local.get $pos) (i32.const 1)))
        (i32.store8 (local.get $pos) (i32.const 45))
      )
    )
    (call $log (local.get $pos) (i32.sub (i32.const {num_end}) (local.get $pos)))
  )

  (func (export "run")
    (local $i i32)
    (local $code i32)
    (local $len i32)
    (block $break
      (loop $loop
        (br_if $break (i32.ge_u (local.get $i) (i32.const {count})))
        (local.set $code
          (call $http_request
            (i32.const {m_off}) (i32.const {m_len})
            (i32.const {u_off}) (i32.const {u_len})
            (i32.const {h_off}) (i32.const {h_len})
            (i32.const {b_off}) (i32.const {b_len})))
        (call $log_i32 (local.get $code))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $loop)
      )
    )
    {read_resp}
  )
)"#,
        m_esc = escape_wat(method),
        u_esc = escape_wat(url),
        h_esc = escape_wat(headers),
        b_esc = escape_wat(body),
        num_end = num_buf + 32,
    )
}

/// Reads an HTTP request head from a TCP stream (up to `\r\n\r\n`).
fn read_request_head(stream: &mut std::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        match stream.read(&mut tmp) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

/// Spawns a local HTTP server on `127.0.0.1:0` handling up to `max_conns` connections.
fn spawn_server<F>(
    max_conns: usize,
    handler: F,
) -> (String, Arc<AtomicUsize>, thread::JoinHandle<()>)
where
    F: Fn(&str, &mut std::net::TcpStream) + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0");
    let port = listener.local_addr().unwrap().port();
    let origin = format!("http://127.0.0.1:{port}");
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_bg = hits.clone();
    let handle = thread::spawn(move || {
        for _ in 0..max_conns {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            hits_bg.fetch_add(1, Ordering::SeqCst);
            let req = read_request_head(&mut stream);
            handler(&req, &mut stream);
        }
    });
    (origin, hits, handle)
}

fn net_grant() -> BTreeSet<Capability> {
    BTreeSet::from([Capability::Network])
}

#[test]
fn undeclared_network_import_is_refused_at_load() {
    let wat = http_wat("GET", "https://api.example.com/v1", "", "", 1, false);
    let err = load(&bundle_from_wat("", &wat)).err().unwrap();
    assert!(
        matches!(
            err,
            LoadError::MissingCapability {
                capability: Capability::Network,
                ..
            }
        ),
        "{err}"
    );
}

#[test]
fn without_network_grant_app_stops_with_capability_denied() {
    let wat = http_wat("GET", "https://api.example.com/v1", "", "", 1, false);
    let manifest = "[capabilities]\nnetwork = [\"https://api.example.com\"]\n";
    let app = load(&bundle_from_wat(manifest, &wat)).unwrap();
    let logs = Logs::default();
    let err = app
        .run(logs.options(BTreeSet::new(), &Storage::new()))
        .unwrap_err();
    assert!(
        matches!(
            err,
            RunError::CapabilityDenied(ref d)
                if d.capability == Capability::Network && d.function == "omnirt.http_request"
        ),
        "{err:?}"
    );
}

#[test]
fn allowed_origin_succeeds_and_reads_headers_and_body_with_grow_on_retry() {
    let saw_client_header = Arc::new(AtomicBool::new(false));
    let saw_bg = saw_client_header.clone();
    let body_payload = "hello-from-local-server-".repeat(6);
    let body_bg = body_payload.clone();

    let (origin, hits, handle) = spawn_server(1, move |req, stream| {
        if req.to_ascii_lowercase().contains("x-client: omnirt") {
            saw_bg.store(true, Ordering::SeqCst);
        }
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nX-Demo: works\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body_bg.len(),
            body_bg
        );
        let _ = stream.write_all(resp.as_bytes());
    });

    let wat = http_wat(
        "GET",
        &format!("{origin}/hello"),
        "X-Client: omnirt\n",
        "",
        1,
        true,
    );
    let manifest = format!("[capabilities]\nnetwork = [\"{origin}\"]\n");
    let app = load(&bundle_from_wat(&manifest, &wat)).unwrap();
    let logs = Logs::default();
    app.run(RunOptions {
        allowed_origins: BTreeSet::from([origin.parse::<Origin>().unwrap()]),
        allow_local_network: true,
        ..logs.options(net_grant(), &Storage::new())
    })
    .unwrap();

    handle.join().unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(saw_client_header.load(Ordering::SeqCst));

    let lines = logs.lines();
    assert_eq!(lines.len(), 3, "logs: {lines:?}");
    assert_eq!(lines[0], "200");
    assert!(lines[1].contains("x-demo: works"), "headers: {}", lines[1]);
    assert_eq!(lines[2], body_payload);
}

#[test]
fn refused_origin_and_disabled_local_network_return_origin_denied() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let origin = format!("http://127.0.0.1:{port}");

    let wat = http_wat("GET", &format!("{origin}/secret"), "", "", 1, false);
    let manifest = format!("[capabilities]\nnetwork = [\"{origin}\"]\n");
    let app = load(&bundle_from_wat(&manifest, &wat)).unwrap();

    // Case 1: --allow-origin omitted -> denied even with allow_local_network = true.
    let logs = Logs::default();
    app.run(RunOptions {
        allowed_origins: BTreeSet::new(),
        allow_local_network: true,
        ..logs.options(net_grant(), &Storage::new())
    })
    .unwrap();
    assert_eq!(logs.lines(), [status::ERR_ORIGIN_DENIED.to_string()]);

    // Case 2: origin in both lists, but --allow-local-network is false -> denied.
    let logs = Logs::default();
    app.run(RunOptions {
        allowed_origins: BTreeSet::from([origin.parse::<Origin>().unwrap()]),
        allow_local_network: false,
        ..logs.options(net_grant(), &Storage::new())
    })
    .unwrap();
    assert_eq!(logs.lines(), [status::ERR_ORIGIN_DENIED.to_string()]);

    // Neither case should have touched the socket.
    assert!(listener.accept().is_err());
}

#[test]
fn redirect_to_allowed_origin_succeeds_and_strips_authorization_cross_origin() {
    let saw_auth = Arc::new(AtomicBool::new(false));
    let saw_auth_bg = saw_auth.clone();
    let (origin_b, hits_b, handle_b) = spawn_server(1, move |req, stream| {
        if req.to_ascii_lowercase().contains("authorization:") {
            saw_auth_bg.store(true, Ordering::SeqCst);
        }
        let resp = "HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nlanded";
        let _ = stream.write_all(resp.as_bytes());
    });

    let target_b = format!("{origin_b}/target");
    let (origin_a, hits_a, handle_a) = spawn_server(1, move |_req, stream| {
        let resp = format!(
            "HTTP/1.1 302 Found\r\nLocation: {target_b}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let _ = stream.write_all(resp.as_bytes());
    });

    let wat = http_wat(
        "GET",
        &format!("{origin_a}/start"),
        "Authorization: Bearer top-secret\n",
        "",
        1,
        true,
    );
    let manifest = format!("[capabilities]\nnetwork = [\"{origin_a}\", \"{origin_b}\"]\n");
    let app = load(&bundle_from_wat(&manifest, &wat)).unwrap();
    let logs = Logs::default();
    app.run(RunOptions {
        allowed_origins: BTreeSet::from([
            origin_a.parse::<Origin>().unwrap(),
            origin_b.parse::<Origin>().unwrap(),
        ]),
        allow_local_network: true,
        ..logs.options(net_grant(), &Storage::new())
    })
    .unwrap();

    handle_a.join().unwrap();
    handle_b.join().unwrap();
    assert_eq!(hits_a.load(Ordering::SeqCst), 1);
    assert_eq!(hits_b.load(Ordering::SeqCst), 1);
    assert!(
        !saw_auth.load(Ordering::SeqCst),
        "Authorization header must be stripped on cross-origin redirect"
    );
    let lines = logs.lines();
    assert_eq!(lines[0], "200");
    assert_eq!(lines[2], "landed");
}

#[test]
fn redirect_to_refused_origin_returns_origin_denied() {
    let listener_b = TcpListener::bind("127.0.0.1:0").unwrap();
    listener_b.set_nonblocking(true).unwrap();
    let origin_b = format!(
        "http://127.0.0.1:{}",
        listener_b.local_addr().unwrap().port()
    );

    let target_b = format!("{origin_b}/private");
    let (origin_a, hits_a, handle_a) = spawn_server(1, move |_req, stream| {
        let resp = format!(
            "HTTP/1.1 302 Found\r\nLocation: {target_b}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let _ = stream.write_all(resp.as_bytes());
    });

    let wat = http_wat("GET", &format!("{origin_a}/go"), "", "", 1, false);
    let manifest = format!("[capabilities]\nnetwork = [\"{origin_a}\"]\n");
    let app = load(&bundle_from_wat(&manifest, &wat)).unwrap();
    let logs = Logs::default();
    app.run(RunOptions {
        allowed_origins: BTreeSet::from([origin_a.parse::<Origin>().unwrap()]),
        allow_local_network: true,
        ..logs.options(net_grant(), &Storage::new())
    })
    .unwrap();

    handle_a.join().unwrap();
    assert_eq!(hits_a.load(Ordering::SeqCst), 1);
    assert_eq!(logs.lines(), [status::ERR_ORIGIN_DENIED.to_string()]);
    assert!(listener_b.accept().is_err());
}

#[test]
fn redirect_cap_returns_too_many_redirects() {
    let (origin, hits, handle) = spawn_server(6, move |_req, stream| {
        let resp = "HTTP/1.1 302 Found\r\nLocation: /again\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(resp.as_bytes());
    });

    let wat = http_wat("GET", &format!("{origin}/loop"), "", "", 1, false);
    let manifest = format!("[capabilities]\nnetwork = [\"{origin}\"]\n");
    let app = load(&bundle_from_wat(&manifest, &wat)).unwrap();
    let logs = Logs::default();
    app.run(RunOptions {
        allowed_origins: BTreeSet::from([origin.parse::<Origin>().unwrap()]),
        allow_local_network: true,
        ..logs.options(net_grant(), &Storage::new())
    })
    .unwrap();

    handle.join().unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 6);
    assert_eq!(logs.lines(), [status::ERR_TOO_MANY_REDIRECTS.to_string()]);
}

#[test]
fn forbidden_host_header_returns_invalid_request() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let origin = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());

    let wat = http_wat(
        "GET",
        &format!("{origin}/x"),
        "Host: evil.example.com\n",
        "",
        1,
        false,
    );
    let manifest = format!("[capabilities]\nnetwork = [\"{origin}\"]\n");
    let app = load(&bundle_from_wat(&manifest, &wat)).unwrap();
    let logs = Logs::default();
    app.run(RunOptions {
        allowed_origins: BTreeSet::from([origin.parse::<Origin>().unwrap()]),
        allow_local_network: true,
        ..logs.options(net_grant(), &Storage::new())
    })
    .unwrap();

    assert_eq!(logs.lines(), [status::ERR_INVALID_REQUEST.to_string()]);
    assert!(listener.accept().is_err());
}

#[test]
fn oversized_response_body_returns_response_too_large() {
    let (origin, hits, handle) = spawn_server(1, move |_req, stream| {
        let oversized = vec![b'A'; omnirt_host::network::MAX_RESPONSE_BODY_BYTES + 1];
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            oversized.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&oversized);
    });

    let wat = http_wat("GET", &format!("{origin}/big"), "", "", 1, false);
    let manifest = format!("[capabilities]\nnetwork = [\"{origin}\"]\n");
    let app = load(&bundle_from_wat(&manifest, &wat)).unwrap();
    let logs = Logs::default();
    app.run(RunOptions {
        allowed_origins: BTreeSet::from([origin.parse::<Origin>().unwrap()]),
        allow_local_network: true,
        ..logs.options(net_grant(), &Storage::new())
    })
    .unwrap();

    handle.join().unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert_eq!(logs.lines(), [status::ERR_RESPONSE_TOO_LARGE.to_string()]);
}

#[test]
fn slow_server_respects_run_timeout_deadline() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let _server = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let _ = read_request_head(&mut stream);
            thread::sleep(Duration::from_secs(3));
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
        }
    });

    let wat = http_wat("GET", &format!("{origin}/slow"), "", "", 1, false);
    let manifest =
        format!("[limits]\ntimeout_ms = 250\n\n[capabilities]\nnetwork = [\"{origin}\"]\n");
    let app = load(&bundle_from_wat(&manifest, &wat)).unwrap();
    let logs = Logs::default();

    let started = Instant::now();
    let outcome = app.run(RunOptions {
        allowed_origins: BTreeSet::from([origin.parse::<Origin>().unwrap()]),
        allow_local_network: true,
        ..logs.options(net_grant(), &Storage::new())
    });
    let elapsed = started.elapsed();

    assert!(
        elapsed < Duration::from_millis(1500),
        "slow server outlived run timeout: took {elapsed:?}"
    );
    match outcome {
        Ok(_) => assert_eq!(logs.lines(), [status::ERR_TIMEOUT.to_string()]),
        Err(RunError::Limit(LimitExceeded::Timeout { .. })) => {}
        Err(other) => panic!("expected timeout or ERR_TIMEOUT, got {other:?}"),
    }
}

#[test]
fn per_run_request_cap_enforces_20_requests() {
    let cap = omnirt_host::network::MAX_REQUESTS_PER_RUN;
    let (origin, hits, handle) = spawn_server(cap, move |_req, stream| {
        let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
        let _ = stream.write_all(resp.as_bytes());
    });

    let wat = http_wat("GET", &format!("{origin}/ping"), "", "", cap + 1, false);
    let manifest = format!("[capabilities]\nnetwork = [\"{origin}\"]\n");
    let app = load(&bundle_from_wat(&manifest, &wat)).unwrap();
    let logs = Logs::default();
    app.run(RunOptions {
        allowed_origins: BTreeSet::from([origin.parse::<Origin>().unwrap()]),
        allow_local_network: true,
        ..logs.options(net_grant(), &Storage::new())
    })
    .unwrap();

    handle.join().unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), cap);
    let lines = logs.lines();
    assert_eq!(lines.len(), cap + 1);
    for line in &lines[..cap] {
        assert_eq!(line, "200");
    }
    assert_eq!(lines[cap], status::ERR_TOO_MANY_REQUESTS.to_string());
}
