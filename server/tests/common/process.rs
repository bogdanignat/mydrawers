//! The real binary, started as a process.

use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
};

pub fn mydrawers(argument: &str, bind: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mydrawers"));
    command
        .arg(argument)
        .env_clear()
        .env("MYDRAWERS_BIND", bind);
    command
}

/// Starts the server on a free port and returns it with the address it listens on and what it
/// logged before that.
pub fn start_server(database: &Path) -> (Child, String, String) {
    let mut server = mydrawers("serve", "127.0.0.1:0")
        .env("MYDRAWERS_DATABASE_PATH", database)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = BufReader::new(server.stdout.as_mut().unwrap());
    let mut log = String::new();
    let address = loop {
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        if let Some((_, address)) = line.trim().split_once("listening on ") {
            break address.to_owned();
        }
        // An empty line means that the server has already exited.
        assert_ne!(line, "", "{log}");
        log += &line;
    };
    (server, address, log)
}
