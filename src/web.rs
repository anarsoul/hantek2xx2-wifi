//! HTTP for both modes, and the status page of the bridge.

use alloc::string::String;

use bridge::http::{self, Parsed};
use bridge::network::SSID;
use bridge::page::{self, Report};
use embassy_net::Stack;
use embassy_net::tcp::{Error, TcpSocket};
use embassy_time::{Duration, with_timeout};
use embedded_io_async::Write;

use crate::wifi::{self, Name};
use crate::{power, tcp, usb};

pub const PORT: u16 = 80;
/// How long a browser may take for a request and for the reply.
pub const PATIENCE: Duration = Duration::from_secs(10);
/// Browsers open more than one connection.
const PAGES: usize = 2;

pub const OK: &str = "200 OK";
pub const REFUSED: &str = "400 Bad Request";

/// Reads a whole request and gives its length; `Some(0)` if it is not one
/// or does not fit, None if the browser is gone.
pub async fn receive(socket: &mut TcpSocket<'_>, bytes: &mut [u8]) -> Option<usize> {
    let mut n = 0;
    loop {
        match http::parse(&bytes[..n]) {
            Parsed::Bad => return Some(0),
            Parsed::Head(request) if request.body.len() >= request.length => return Some(n),
            Parsed::Head(_) | Parsed::More => {}
        }
        if n == bytes.len() {
            return Some(0);
        }
        match socket.read(&mut bytes[n..]).await {
            Ok(0) | Err(_) => return None,
            Ok(read) => n += read,
        }
    }
}

/// Sends a page. `status` may have more lines of the head after it.
pub async fn send(socket: &mut TcpSocket<'_>, status: &str, text: &str) -> Result<(), Error> {
    let head = alloc::format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        text.len()
    );
    socket.write_all(head.as_bytes()).await?;
    socket.write_all(text.as_bytes()).await?;
    socket.flush().await
}

pub async fn close(socket: &mut TcpSocket<'_>) {
    socket.close();
    let _ = with_timeout(Duration::from_secs(1), socket.flush()).await;
    socket.abort();
    let _ = with_timeout(Duration::from_secs(1), socket.flush()).await;
}

fn status(stack: Stack<'static>, host: &str, ssid: &str) -> String {
    let scope = usb::name();
    let report = Report {
        host,
        ssid,
        address: stack
            .config_v4()
            .map_or([0; 4], |c| c.address.address().octets()),
        signal: wifi::signal(),
        scope: scope.as_deref(),
        busy: tcp::CLIENT.try_get() == Some(true),
        power: power::power(),
        input: power::input(),
    };
    let mut text = String::new();
    let _ = page::status(&mut text, &report);
    text
}

#[embassy_executor::task(pool_size = PAGES)]
async fn serve(stack: Stack<'static>, host: Name, ssid: heapless::String<SSID>) {
    let (mut rx, mut tx) = ([0; 512], [0; 2048]);
    let mut bytes = [0; 2048];
    loop {
        let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
        socket.set_timeout(Some(PATIENCE));
        if socket.accept(PORT).await.is_err() {
            continue;
        }
        if let Some(n) = receive(&mut socket, &mut bytes).await {
            let _ = match http::parse(&bytes[..n]) {
                Parsed::Head(request) if request.method == "GET" => {
                    if request.path == "/" {
                        send(&mut socket, OK, &status(stack, &host, &ssid)).await
                    } else {
                        send(&mut socket, "404 Not Found", "").await
                    }
                }
                _ => send(&mut socket, REFUSED, "").await,
            };
        }
        close(&mut socket).await;
    }
}

pub fn start(
    spawner: embassy_executor::Spawner,
    stack: Stack<'static>,
    host: &Name,
    ssid: &heapless::String<SSID>,
) {
    for _ in 0..PAGES {
        spawner.spawn(serve(stack, host.clone(), ssid.clone()).unwrap());
    }
}
