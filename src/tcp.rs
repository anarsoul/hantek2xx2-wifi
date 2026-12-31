//! The TCP port: a program that connects has the serial port of the scope,
//! and the bytes go through as they are. A web browser gets them through a
//! WebSocket on the same port, see `websocket.rs`.

use core::sync::atomic::{AtomicU32, Ordering};

use bridge::http::{self, Parsed};
use bridge::websocket::{self, Accept, Decoder, Frame, ROOM, Received, Start};
use embassy_futures::select::{Either, select};
use embassy_net::Stack;
use embassy_net::tcp::{TcpReader, TcpSocket, TcpWriter};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::mutex::Mutex;
use embassy_sync::signal::Signal;
use embassy_sync::watch::Watch;
use embassy_time::{Duration, Instant, Timer, with_timeout};
use embedded_io_async::Write;

use crate::wifi::Name;
use crate::{usb, web};

/// As the virtual scope of hantek2xx2-fw.
const PORT: u16 = 5025;
/// The program that has the scope, and one that waits for it.
const PROGRAMS: usize = 2;

/// How often a program that says nothing is asked whether it is there, and
/// how long it may stay silent then.
const KEEP_ALIVE: Duration = Duration::from_secs(5);
const TIMEOUT: Duration = Duration::from_secs(20);
/// How long a program that closed its side still gets replies, counted from
/// the last byte: as `nc` with a pipe at its input.
const LINGER: Duration = Duration::from_millis(500);
/// How long the end of a connection may take.
const CLOSE: Duration = Duration::from_secs(2);

/// A browser sends its request as soon as it is connected. A program that has
/// sent nothing by then is one for the plain port.
const FIRST_BYTES: Duration = Duration::from_millis(200);
/// How long a browser may take for its request, and its bytes at the most.
const REQUEST: Duration = Duration::from_secs(2);
const REQUEST_SIZE: usize = 2048;

/// Whether a program has the scope.
pub static CLIENT: Watch<CriticalSectionRawMutex, bool, 1> = Watch::new();
/// The scope is for one program at a time. An update takes the turn too.
pub static TURN: Mutex<CriticalSectionRawMutex, ()> = Mutex::new(());
/// When bytes last went through, in ms since the start.
static LAST: AtomicU32 = AtomicU32::new(0);

fn now() -> u32 {
    Instant::now().as_millis() as u32
}

/// Whether bytes went through in the last `ms`.
pub fn traffic(ms: u32) -> bool {
    CLIENT.try_get() == Some(true) && now().wrapping_sub(LAST.load(Ordering::Relaxed)) < ms
}

/// A frame for the browser besides the bytes of the scope. It goes through
/// `send`, so that it does not end up inside another one.
type Answer = Signal<CriticalSectionRawMutex, Frame>;

/// Whether the first bytes are those of a request of HTTP. Takes none.
async fn is_request(from: &mut TcpReader<'_>) -> bool {
    let first = async {
        loop {
            match from.read_with(|bytes| (0, websocket::start(bytes))).await {
                Ok(Start::Request) => return true,
                // The rest of it is on its way.
                Ok(Start::More) => Timer::after(Duration::from_millis(5)).await,
                Ok(Start::Plain) | Err(_) => return false,
            }
        }
    };
    with_timeout(FIRST_BYTES, first).await == Ok(true)
}

/// Reads the request of a browser, and refuses all but a WebSocket. None if
/// the connection is to end.
async fn handshake(socket: &mut TcpSocket<'_>, host: &Name, address: [u8; 4]) -> Option<Accept> {
    let mut bytes = [0; REQUEST_SIZE];
    let read = web::read(socket, &mut bytes, 0, |_| true);
    let n = with_timeout(REQUEST, read).await.ok()??;
    let answer = match http::parse(&bytes[..n]) {
        Parsed::Head(request) => {
            websocket::answer(&request, host, address).inspect_err(|(status, _)| {
                log::warn!("tcp: {status:?}, origin {:?}", request.origin);
            })
        }
        _ => Err((web::REFUSED, "")),
    };
    match answer {
        Ok(accept) => Some(accept),
        Err((status, why)) => {
            refuse(socket, status, why).await;
            None
        }
    }
}

async fn refuse(socket: &mut TcpSocket<'_>, status: &str, why: &str) {
    let reply = async {
        let _ = web::send(socket, status, web::TEXT, why).await;
        web::drain(socket).await;
    };
    let _ = with_timeout(CLOSE, reply).await;
}

async fn agree(socket: &mut TcpSocket<'_>, accept: &Accept) -> bool {
    let reply = alloc::format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\
         Connection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    socket.write_all(reply.as_bytes()).await.is_ok()
}

/// From the program to the scope. Ends some time after the program closed
/// its side, or at once with the connection.
async fn receive(from: &mut TcpReader<'_>) {
    // A browser can connect first and send a request later: its body is not
    // for the scope.
    if from.read_with(|_| (0, ())).await.is_ok() && is_request(from).await {
        log::warn!("tcp: a late request of a browser is refused");
        return;
    }
    let mut bytes = [0; 256];
    loop {
        match from.read(&mut bytes).await {
            Ok(0) => break,
            Ok(n) => {
                LAST.store(now(), Ordering::Relaxed);
                usb::TO_SCOPE.write_all(&bytes[..n]).await;
            }
            Err(_) => return,
        }
    }
    LAST.store(now(), Ordering::Relaxed);
    while traffic(LINGER.as_millis() as u32) {
        Timer::after(Duration::from_millis(50)).await;
    }
}

/// From a browser to the scope. Ends with the connection: a browser closes
/// both sides.
async fn receive_web(from: &mut TcpReader<'_>, answer: &Answer) {
    let mut decoder = Decoder::default();
    let mut bytes = [0; 256];
    let close = loop {
        let n = match from.read(&mut bytes).await {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        LAST.store(now(), Ordering::Relaxed);
        if let Some(close) = pass_on(&mut decoder, &mut bytes[..n], answer).await {
            break close;
        }
    };
    answer.signal(close);
    // `send` ends the connection after it, unless the browser reads nothing.
    Timer::after(CLOSE).await;
}

/// Gives the last frame for the browser when the connection is to end.
async fn pass_on(decoder: &mut Decoder, mut bytes: &mut [u8], answer: &Answer) -> Option<Frame> {
    while !bytes.is_empty() {
        let used = match decoder.next(bytes) {
            Ok((used, received)) => {
                match received {
                    Received::Bytes(bytes) => usb::TO_SCOPE.write_all(bytes).await,
                    Received::Pong(frame) => answer.signal(frame),
                    Received::Close(frame) => return Some(frame),
                    Received::Nothing => {}
                }
                used
            }
            Err(websocket::Invalid) => {
                log::warn!("tcp: a bad frame");
                return Some(websocket::protocol_error());
            }
        };
        bytes = &mut bytes[used..];
    }
    None
}

/// From the scope to the program. With `answer` it is a browser.
async fn send(to: &mut TcpWriter<'_>, answer: Option<&Answer>) {
    let mut bytes = [0; ROOM + 2048];
    loop {
        // Without a browser there is never an answer.
        let frame = async {
            match answer {
                Some(answer) => answer.wait().await,
                None => core::future::pending().await,
            }
        };
        let n = match select(frame, usb::FROM_SCOPE.read(&mut bytes[ROOM..])).await {
            Either::First(frame) => {
                if to.write_all(&frame).await.is_err() || websocket::is_close(&frame) {
                    return;
                }
                continue;
            }
            Either::Second(n) => n,
        };
        LAST.store(now(), Ordering::Relaxed);
        let start = match answer {
            Some(_) => websocket::message(&mut bytes, n as u16),
            None => ROOM,
        };
        if to.write_all(&bytes[start..ROOM + n]).await.is_err() {
            return;
        }
    }
}

/// Carries the bytes until one side ends.
async fn carry(socket: &mut TcpSocket<'_>, browser: bool) {
    let answer = Answer::new();
    let (mut reader, mut writer) = socket.split();
    if browser {
        let send = send(&mut writer, Some(&answer));
        select(receive_web(&mut reader, &answer), send).await;
    } else {
        select(receive(&mut reader), send(&mut writer, None)).await;
    }
}

#[embassy_executor::task(pool_size = PROGRAMS)]
async fn serve(stack: Stack<'static>, host: Name) {
    let mut scope = usb::SCOPE.receiver().unwrap();
    let (mut rx, mut tx) = ([0; 1024], [0; 8192]);
    loop {
        let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
        socket.set_keep_alive(Some(KEEP_ALIVE));
        socket.set_timeout(Some(TIMEOUT));
        // Commands and most replies are short.
        socket.set_nagle_enabled(false);
        if let Err(e) = socket.accept(PORT).await {
            log::warn!("tcp: {e:?}");
            continue;
        }
        let peer = socket.remote_endpoint();
        // Before the wait for the scope: only what is not refused waits.
        let mut accept = None;
        if is_request(&mut socket.split().0).await {
            accept = handshake(&mut socket, &host, web::address(stack)).await;
            if accept.is_none() {
                web::close(&mut socket).await;
                continue;
            }
        }
        {
            let _turn = TURN.lock().await;
            // It may be gone after the wait.
            if socket.may_send() {
                if usb::open().await {
                    log::info!("tcp: {peer:?} has the scope");
                    CLIENT.sender().send(true);
                    let carry = async {
                        let agreed = match &accept {
                            Some(accept) => agree(&mut socket, accept).await,
                            None => true,
                        };
                        if agreed {
                            carry(&mut socket, accept.is_some()).await;
                        }
                    };
                    select(carry, scope.changed_and(|there| !there)).await;
                    CLIENT.sender().send(false);
                    usb::close();
                    log::info!("tcp: {peer:?} is done");
                } else {
                    log::warn!("tcp: no scope for {peer:?}");
                    if accept.is_some() {
                        refuse(&mut socket, "503 Service Unavailable", "There is no scope.").await;
                    }
                }
            }
        }
        socket.close();
        // `flush` ends when the other side has taken all of it.
        let _ = with_timeout(CLOSE, socket.flush()).await;
        socket.abort();
        let _ = with_timeout(CLOSE, socket.flush()).await;
    }
}

pub fn start(spawner: embassy_executor::Spawner, stack: Stack<'static>, host: &Name) {
    for _ in 0..PROGRAMS {
        spawner.spawn(serve(stack, host.clone()).unwrap());
    }
}
