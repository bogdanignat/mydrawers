use std::{
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

fn mydrawers(argument: &str, bind: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mydrawers"));
    command
        .arg(argument)
        .env_clear()
        .env("MYDRAWERS_BIND", bind);
    command
}

/// Starts the server on a free port and returns it with the address it listens on.
fn start_server() -> (Child, String) {
    let mut server = mydrawers("serve", "127.0.0.1:0")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(server.stdout.as_mut().unwrap())
        .read_line(&mut line)
        .unwrap();
    let (_, address) = line.trim().split_once("listening on ").expect(&line);
    let address = address.to_owned();
    (server, address)
}

fn healthcheck_passes(address: &str) -> bool {
    let output = mydrawers("healthcheck", address).output().unwrap();
    output.status.success()
}

#[test]
fn stops_cleanly_on_signal_even_with_a_stalled_client() {
    for signal in ["TERM", "INT"] {
        let (mut server, address) = start_server();
        assert!(healthcheck_passes(&address));

        let mut stalled = TcpStream::connect(&address).unwrap();
        stalled.write_all(b"GET / HTTP/1.1\r\n").unwrap();

        let kill = format!("kill -{signal} {}", server.id());
        assert!(
            Command::new("sh")
                .args(["-c", &kill])
                .status()
                .unwrap()
                .success()
        );
        let asked_to_stop = Instant::now();
        assert_eq!(server.wait().unwrap().code(), Some(0), "SIG{signal}");
        assert!(asked_to_stop.elapsed() < Duration::from_secs(2));
        assert!(!healthcheck_passes(&address));
    }
}

#[test]
fn refuses_to_start_with_an_unknown_module() {
    let output = mydrawers("serve", "127.0.0.1:0")
        .env("MYDRAWERS_MODULES", "tasks")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown module `tasks`"));
}
