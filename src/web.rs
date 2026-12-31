//! HTTP for both modes, and the page of the bridge with what it asks for.

use alloc::string::String;
use core::cell::RefCell;

use bridge::http::{self, Parsed, Request};
use bridge::network::SSID;
use bridge::page::{self, Report};
use bridge::token::{self, LONGEST, Token};
use embassy_net::Stack;
use embassy_net::tcp::{Error, TcpSocket};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_time::{Duration, Instant, with_timeout};
use embedded_io_async::Write;

use crate::mode::{self, Mode};
use crate::store::Shared;
use crate::wifi::{self, Name};
use crate::{flash, ota, power, stack, tcp, usb};

pub const PORT: u16 = 80;
/// How long a browser may take for a request and for the reply.
pub const PATIENCE: Duration = Duration::from_secs(10);
/// Browsers open more than one connection, and an update keeps one.
const PAGES: usize = 3;

pub const OK: &str = "200 OK";
pub const REFUSED: &str = "400 Bad Request";
const FORBIDDEN: &str = "403 Forbidden";

pub const HTML: &str = "text/html";
const JSON: &str = "application/json";
pub const TEXT: &str = "text/plain";

/// The token, as it is in the flash.
static TOKEN: Mutex<CriticalSectionRawMutex, RefCell<Token>> =
    Mutex::new(RefCell::new(Token::new()));

fn token() -> Token {
    TOKEN.lock(|t| t.borrow().clone())
}

/// Reads until `enough` of the request is there, and gives how many bytes
/// there are; `Some(0)` if it is not a request or does not fit, None if the
/// browser is gone.
pub async fn read(
    socket: &mut TcpSocket<'_>,
    bytes: &mut [u8],
    mut n: usize,
    enough: impl Fn(&Request) -> bool,
) -> Option<usize> {
    loop {
        match http::parse(&bytes[..n]) {
            Parsed::Bad => return Some(0),
            Parsed::Head(request) if enough(&request) => return Some(n),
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

/// Reads a whole request, see `read`.
pub async fn receive(socket: &mut TcpSocket<'_>, bytes: &mut [u8]) -> Option<usize> {
    read(socket, bytes, 0, |r| r.body.len() >= r.length).await
}

/// Sends a reply. `status` may have more lines of the head after it.
pub async fn send(
    socket: &mut TcpSocket<'_>,
    status: &str,
    kind: &str,
    text: &str,
) -> Result<(), Error> {
    let head = alloc::format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nX-Frame-Options: DENY\r\n\
         Connection: close\r\n\r\n",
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

/// Takes the rest of a body that nobody wants: a connection that ends before
/// it was read is reset, and the browser does not show the reply.
pub async fn drain(socket: &mut TcpSocket<'_>) {
    socket.close();
    let mut bytes = [0; 256];
    let rest = async { while !matches!(socket.read(&mut bytes).await, Ok(0) | Err(_)) {} };
    let _ = with_timeout(PATIENCE, rest).await;
}

/// The address of the bridge.
pub fn address(stack: Stack<'static>) -> [u8; 4] {
    let config = stack.config_v4();
    config.map_or([0; 4], |c| c.address.address().octets())
}

/// What the page is told about and needs for its buttons.
struct Bridge {
    stack: Stack<'static>,
    host: Name,
    ssid: heapless::String<SSID>,
    store: &'static Shared,
}

impl Bridge {
    fn status(&self) -> String {
        let scope = usb::name();
        let report = Report {
            version: ota::VERSION,
            slot: ota::slot(),
            uptime: Instant::now().as_secs(),
            host: &self.host,
            ssid: &self.ssid,
            address: address(self.stack),
            signal: wifi::signal(),
            point: wifi::point(),
            scope: scope.as_deref(),
            busy: tcp::CLIENT.try_get() == Some(true),
            updating: ota::busy(),
            power: power::power(),
            level: power::level(),
            input: power::input(),
            token: !token().is_empty(),
            stack_free: stack::free(),
            flash: &flash::text(),
        };
        let mut text = String::new();
        let _ = page::json(&mut text, &report);
        text
    }

    /// Whether the request may change something; the reply if not.
    fn admit(&self, request: &Request) -> Result<(), ota::Refusal> {
        if !request.is_from_here(&self.host, address(self.stack)) {
            log::warn!(
                "web: refused, host {:?}, origin {:?}",
                request.host,
                request.origin
            );
            return Err((FORBIDDEN, "The request comes from another site."));
        }
        if !token::allows(&token(), request.authorization) {
            return Err(("401 Unauthorized", "The token is missing or wrong."));
        }
        Ok(())
    }

    async fn change_token(&self, form: &[u8]) -> Result<(), ota::Refusal> {
        let new = http::field::<LONGEST>(form, "token").filter(|t| token::valid(t));
        let new = new.ok_or((
            REFUSED,
            "A token has 8 to 32 letters, digits or signs, without spaces.",
        ))?;
        let Ok(mut store) = self.store.try_lock() else {
            return Err(("409 Conflict", "An update is running."));
        };
        if !store.save_token(&new).await {
            return Err(("500 Internal Server Error", "The token was not saved."));
        }
        TOKEN.lock(|t| t.replace(new));
        Ok(())
    }

    /// Answers a request, and gives the mode to restart in, if any.
    async fn answer(&self, socket: &mut TcpSocket<'_>, bytes: &mut [u8]) -> Option<Mode> {
        let n = read(socket, bytes, 0, |_| true).await?;
        let Parsed::Head(request) = http::parse(&bytes[..n]) else {
            let _ = send(socket, REFUSED, TEXT, "").await;
            return None;
        };
        let (method, path) = (request.method, request.path);
        if method == "GET" {
            let _ = match path {
                "/" => send(socket, OK, HTML, page::BRIDGE).await,
                "/api/status" => send(socket, OK, JSON, &self.status()).await,
                _ => send(socket, "404 Not Found", TEXT, "").await,
            };
            return None;
        }

        let mut next = None;
        let result = match (self.admit(&request), method, path) {
            (Err(refusal), ..) => Err(refusal),
            (_, "POST", "/api/update") => {
                ota::install(self.store, request.body, request.length, socket)
                    .await
                    .inspect(|_| next = Some(Mode::Bridge))
            }
            (_, "POST", "/api/sleep" | "/api/setup") if ota::busy() => {
                Err(("409 Conflict", "An update is running."))
            }
            (_, "POST", "/api/sleep") => {
                next = Some(Mode::Sleep);
                Ok(Default::default())
            }
            (_, "POST", "/api/setup") => {
                next = Some(Mode::Setup);
                Ok(Default::default())
            }
            (_, "POST", "/api/token") => {
                let n = read(socket, bytes, n, |r| r.body.len() >= r.length).await?;
                match http::parse(&bytes[..n]) {
                    Parsed::Head(r) => self.change_token(&r.body[..r.length]).await,
                    _ => Err((REFUSED, "")),
                }
                .map(|()| Default::default())
            }
            _ => Err(("404 Not Found", "")),
        };
        match result {
            Ok(text) => {
                let _ = send(socket, OK, TEXT, &text).await;
            }
            Err((status, text)) => {
                log::warn!("web: {status}, {text}");
                let _ = send(socket, status, TEXT, text).await;
                drain(socket).await;
            }
        }
        next
    }
}

#[embassy_executor::task(pool_size = PAGES)]
async fn serve(bridge: Bridge) {
    // An update comes faster with more room to receive.
    let (mut rx, mut tx) = ([0; 4096], [0; 2048]);
    let mut bytes = [0; 2048];
    loop {
        let mut socket = TcpSocket::new(bridge.stack, &mut rx, &mut tx);
        socket.set_timeout(Some(PATIENCE));
        if socket.accept(PORT).await.is_err() {
            continue;
        }
        let next = bridge.answer(&mut socket, &mut bytes).await;
        close(&mut socket).await;
        // Only now: the browser has its reply.
        if let Some(mode) = next {
            mode::request(mode);
        }
    }
}

pub fn start(
    spawner: embassy_executor::Spawner,
    stack: Stack<'static>,
    host: &Name,
    ssid: &heapless::String<SSID>,
    store: &'static Shared,
    token: Token,
) {
    TOKEN.lock(|t| t.replace(token));
    for _ in 0..PAGES {
        let bridge = Bridge {
            stack,
            host: host.clone(),
            ssid: ssid.clone(),
            store,
        };
        spawner.spawn(serve(bridge).unwrap());
    }
}
