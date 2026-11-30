//! `serve` in process: it starts on an ephemeral loopback port, answers, and stops (ADM-2.12,
//! API-1.4, IDN-12.6, IDN-12.7).

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use super::*;

const UPSTREAM: &str = "environment = \"test\"\n[identity]\nresource = \"https://a.test.example\"\n\
                        [doors.api]\nenabled = true\nlisten = \"127.0.0.1:0\"\n\
                        [doors.api.tls]\nmode = \"upstream\"\n";

const DEVELOPMENT: &str = "environment = \"development\"\n[identity]\n\
                           resource = \"https://a.test.example\"\ndev_issuer = true\n\
                           [doors.api]\nenabled = true\nlisten = \"127.0.0.1:0\"\n";

fn configuration(name: &str, text: &str) -> Configuration {
    let directory =
        std::env::temp_dir().join(format!("accipiter-serve-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("accipiter.toml");
    std::fs::write(&path, text).unwrap();
    let loaded = load(&[path], &reference_schema().schema).unwrap();
    std::fs::remove_dir_all(&directory).unwrap();
    loaded
}

/// A running `serve`: its address, and the flag that stops it.
struct Running {
    address: Option<SocketAddr>,
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

fn launch(configuration: Configuration) -> Running {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let (sender, receiver) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let door = start_serving(configuration).await.unwrap();
            let address = door.as_ref().map(|door| door.local_address().unwrap());
            sender.send(address).unwrap();
            let stopped = until_stopped(door, async move {
                while !flag.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Ok(())
            })
            .await;
            assert_eq!(stopped, Ok(()));
        });
    });
    let address = receiver.recv_timeout(Duration::from_secs(10)).unwrap();
    Running {
        address,
        stop,
        thread,
    }
}

impl Running {
    fn stop(self) {
        self.stop.store(true, Ordering::SeqCst);
        self.thread.join().unwrap();
    }
}

/// Sends one HTTP/1.1 request and returns the whole response.
fn exchange(address: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

fn get(address: SocketAddr, path: &str, token: Option<&str>) -> String {
    let authorization = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    exchange(
        address,
        &format!("GET {path} HTTP/1.1\r\nHost: a\r\n{authorization}Connection: close\r\n\r\n"),
    )
}

#[test]
fn adm_2_12_serve_starts_on_an_ephemeral_loopback_port_answers_healthz_and_stops() {
    let running = launch(configuration("upstream", UPSTREAM));
    let address = running.address.unwrap();
    assert!(address.ip().is_loopback());
    assert_ne!(address.port(), 0);
    assert!(get(address, "/healthz", None).starts_with("HTTP/1.1 200"));
    running.stop();
    assert!(TcpStream::connect(address).is_err());
}

#[test]
fn api_1_4_with_the_door_turned_off_nothing_listens() {
    let text = UPSTREAM.replace("enabled = true", "enabled = false");
    let running = launch(configuration("off", &text));
    assert_eq!(running.address, None);
    running.stop();
}

#[test]
fn idn_12_6_a_token_of_post_dev_token_passes_through_idn_3() {
    let running = launch(configuration("development", DEVELOPMENT));
    let address = running.address.unwrap();
    let body = r#"{"subject":"alice","scopes":["accipiter:operate"]}"#;
    let response = exchange(
        address,
        &format!(
            "POST /dev/token HTTP/1.1\r\nHost: a\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    );
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    let document = response.split("\r\n\r\n").nth(1).unwrap();
    let document: serde_json::Value = serde_json::from_str(document).unwrap();
    assert_eq!(document["token_type"], "Bearer");
    assert_eq!(document["expires_in"], 300);
    let token = document["access_token"].as_str().unwrap();
    let admitted = get(address, "/v1/admin/status", Some(token));
    assert!(admitted.starts_with("HTTP/1.1 501"), "{admitted}");
    let forged = format!("{token}x");
    let refused = get(address, "/v1/admin/status", Some(&forged));
    assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");
    running.stop();
}

#[test]
fn idn_12_4_every_start_in_development_mode_writes_one_warning_line() {
    assert_eq!(DEVELOPMENT_WARNING.lines().count(), 1);
    assert_eq!(
        DEVELOPMENT_WARNING,
        "WARNING: development mode: the test issuer accepts tokens from POST /dev/token; never use it in production\n"
    );
}

#[test]
fn api_2_2_a_stop_signal_that_cannot_be_awaited_is_a_failure() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let stopped = runtime.block_on(until_stopped(None, async { Err(ServeFailure::Signal) }));
    assert_eq!(stopped, Err(ServeFailure::Signal));
    assert_eq!(
        ServeFailure::Signal.line(),
        "ACC_INTERNAL: cannot wait for the stop signal\n"
    );
    assert_eq!(
        ServeFailure::DoorStopped.line(),
        "ACC_INTERNAL: the door stopped\n"
    );
}
