//! The real binary, started as a process. Nothing here waits forever, so a broken server fails its
//! test instead of blocking the whole suite.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::Path,
    process::{Child, ChildStdout, Command, ExitStatus, Output, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    thread,
    time::{Duration, Instant},
};

use rmcp::serde_json::Value;

const DEADLINE: Duration = Duration::from_secs(20);

/// Killed when it goes out of scope, so also when its test fails.
pub struct Process(pub Child);

impl Process {
    pub fn wait(&mut self) -> ExitStatus {
        let started = Instant::now();
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                return status;
            }
            assert!(started.elapsed() < DEADLINE, "the process does not stop");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// What a process writes, read in the background so that it can always go on writing.
pub struct Lines(Receiver<String>);

impl Lines {
    pub fn of(output: ChildStdout) -> Self {
        let (sender, receiver) = channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let _ = sender.send(line.unwrap());
            }
        });
        Self(receiver)
    }

    /// `None` at the end of the output.
    pub fn next(&self) -> Option<String> {
        match self.0.recv_timeout(DEADLINE) {
            Ok(line) => Some(line),
            Err(RecvTimeoutError::Disconnected) => None,
            Err(RecvTimeoutError::Timeout) => panic!("the process writes nothing"),
        }
    }
}

pub fn mydrawers(argument: &str, bind: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mydrawers"));
    command
        .arg(argument)
        .env_clear()
        .env("MYDRAWERS_BIND", bind);
    command
}

/// Like `Command::output`, for a command that has to end by itself.
pub fn output(command: &mut Command) -> Output {
    let command = command.stdin(Stdio::null()).stdout(Stdio::piped());
    let mut process = Process(command.stderr(Stdio::piped()).spawn().unwrap());
    let status = process.wait();
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let Process(child) = &mut process;
    child
        .stdout
        .take()
        .unwrap()
        .read_to_end(&mut stdout)
        .unwrap();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_end(&mut stderr)
        .unwrap();
    Output {
        status,
        stdout,
        stderr,
    }
}

/// Starts the server on a free port and returns it with the address it listens on and what it
/// logged before that.
pub fn start_server(database: &Path) -> (Process, String, String) {
    let mut command = mydrawers("serve", "127.0.0.1:0");
    command.env("MYDRAWERS_DATABASE_PATH", database);
    let mut server = Process(command.stdout(Stdio::piped()).spawn().unwrap());
    let output = Lines::of(server.0.stdout.take().unwrap());
    let mut log = String::new();
    let address = loop {
        let line = output.next();
        let line = line.unwrap_or_else(|| panic!("the server has stopped: {log}"));
        if let Some((_, address)) = line.trim().split_once("listening on ") {
            break address.to_owned();
        }
        log += &line;
        log += "\n";
    };
    (server, address, log)
}

/// Sends a message to `/mcp` of a started server and returns the whole HTTP response.
pub fn post_mcp(address: &str, host: &str, token: &str, message: &Value) -> String {
    let body = message.to_string();
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(DEADLINE)).unwrap();
    stream.set_write_timeout(Some(DEADLINE)).unwrap();
    write!(
        stream,
        "POST /mcp HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\
         Authorization: Bearer {token}\r\nAccept: application/json, text/event-stream\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}
