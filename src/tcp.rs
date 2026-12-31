//! The TCP port: a program that connects has the serial port of the scope,
//! and the bytes go through as they are.

use core::sync::atomic::{AtomicU32, Ordering};

use embassy_futures::select::select3;
use embassy_net::Stack;
use embassy_net::tcp::{TcpReader, TcpSocket, TcpWriter};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::mutex::Mutex;
use embassy_sync::watch::Watch;
use embassy_time::{Duration, Instant, Timer, with_timeout};
use embedded_io_async::Write;

use crate::usb;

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

/// From the program to the scope. Ends some time after the program closed
/// its side, or at once with the connection.
async fn receive(from: &mut TcpReader<'_>) {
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

/// From the scope to the program.
async fn send(to: &mut TcpWriter<'_>) {
    let mut bytes = [0; 2048];
    loop {
        let n = usb::FROM_SCOPE.read(&mut bytes).await;
        LAST.store(now(), Ordering::Relaxed);
        if to.write_all(&bytes[..n]).await.is_err() {
            return;
        }
    }
}

#[embassy_executor::task(pool_size = PROGRAMS)]
async fn serve(stack: Stack<'static>) {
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
        {
            let _turn = TURN.lock().await;
            // It may be gone after the wait.
            if socket.may_send() {
                if usb::open().await {
                    log::info!("tcp: {peer:?} has the scope");
                    CLIENT.sender().send(true);
                    let (mut reader, mut writer) = socket.split();
                    select3(
                        receive(&mut reader),
                        send(&mut writer),
                        scope.changed_and(|there| !there),
                    )
                    .await;
                    CLIENT.sender().send(false);
                    usb::close();
                    log::info!("tcp: {peer:?} is done");
                } else {
                    log::warn!("tcp: no scope for {peer:?}");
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

pub fn start(spawner: embassy_executor::Spawner, stack: Stack<'static>) {
    for _ in 0..PROGRAMS {
        spawner.spawn(serve(stack).unwrap());
    }
}
