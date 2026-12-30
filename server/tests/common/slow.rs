//! A client that sends the body of a request long after its headers, over a real connection.

use std::{net::SocketAddr, time::Duration};

use mydrawers::app;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};

use super::TestApp;

/// Longer than the server waits for any body, also for a file.
const DEADLINE: Duration = Duration::from_secs(180);

/// Sends only the headers, and returns when the server asks for the body.
pub async fn send_headers(test: &TestApp, headers: &str, body_length: usize) -> TcpStream {
    send_headers_to(serve(test).await, headers, body_length).await
}

/// `send_headers`, to a server from `serve`.
pub async fn send_headers_to(address: SocketAddr, headers: &str, body_length: usize) -> TcpStream {
    let mut stream = start_at(address, headers, body_length).await;
    let expected = b"HTTP/1.1 100 Continue\r\n\r\n";
    let mut answer = vec![0; expected.len()];
    let read = timeout(DEADLINE, stream.read_exact(&mut answer)).await;
    read.unwrap().unwrap();
    assert_eq!(answer, expected);
    stream
}

/// Sends only the headers. `headers` are the first line and what the request needs besides the headers
/// about the body.
pub async fn start(test: &TestApp, headers: &str, body_length: usize) -> TcpStream {
    start_at(serve(test).await, headers, body_length).await
}

/// A new server, for several requests to the same one.
pub async fn serve(test: &TestApp) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app(test.state.clone());
    tokio::spawn(async { axum::serve(listener, router).await });
    address
}

/// `start`, to a server from `serve`.
pub async fn start_at(address: SocketAddr, headers: &str, body_length: usize) -> TcpStream {
    let mut stream = TcpStream::connect(address).await.unwrap();
    let headers = format!(
        "{headers}Connection: close\r\nContent-Length: {body_length}\r\n\
         Expect: 100-continue\r\n\r\n"
    );
    stream.write_all(headers.as_bytes()).await.unwrap();
    stream
}

pub async fn response(mut stream: TcpStream) -> String {
    let mut response = String::new();
    let read = timeout(DEADLINE, stream.read_to_string(&mut response)).await;
    read.unwrap().unwrap();
    response
}
