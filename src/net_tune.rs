//! Best-effort socket tuning. Kernel buffer limits vary across hosts and containers.

use socket2::{Domain, Protocol, SockRef, Socket, TcpKeepalive, Type};
use std::io;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::{TcpStream, UdpSocket};

const TCP_KEEPALIVE_TIME: Duration = Duration::from_secs(30);
const TCP_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(10);
const TCP_KEEPALIVE_RETRIES: u32 = 3;
const HIGH_THROUGHPUT_TCP_BUF: usize = 256 * 1024;
pub const UDP_SIGNALING_BUF: usize = 2 * 1024 * 1024;

pub fn configure_tcp_stream(stream: &TcpStream, keepalive: bool, high_throughput_buf: bool) {
    let _ = stream.set_nodelay(true);
    let socket = SockRef::from(stream);
    if keepalive {
        let ka = TcpKeepalive::new().with_time(TCP_KEEPALIVE_TIME);
        // socket2 supports interval and retry counts on these platforms.
        #[cfg(any(
            target_os = "android",
            target_os = "cygwin",
            target_os = "dragonfly",
            target_os = "emscripten",
            target_os = "freebsd",
            target_os = "fuchsia",
            target_os = "illumos",
            target_os = "ios",
            target_os = "linux",
            target_os = "macos",
            target_os = "netbsd",
            target_os = "nuttx",
            target_os = "tvos",
            target_os = "visionos",
            target_os = "watchos",
            target_os = "windows",
            all(target_os = "wasi", not(target_env = "p1")),
        ))]
        let ka = ka
            .with_interval(TCP_KEEPALIVE_INTERVAL)
            .with_retries(TCP_KEEPALIVE_RETRIES);
        let _ = socket.set_tcp_keepalive(&ka);
    }
    if high_throughput_buf {
        let _ = socket.set_recv_buffer_size(HIGH_THROUGHPUT_TCP_BUF);
        let _ = socket.set_send_buffer_size(HIGH_THROUGHPUT_TCP_BUF);
    }
}

pub fn bind_tuned_udp_socket(addr: SocketAddr, buf_bytes: usize) -> io::Result<UdpSocket> {
    // Leave IPV6_V6ONLY at the platform default, as Tokio does.
    let socket = Socket::new(Domain::for_address(addr), Type::DGRAM, Some(Protocol::UDP))?;
    let _ = socket.set_recv_buffer_size(buf_bytes);
    let _ = socket.set_send_buffer_size(buf_bytes);
    socket.set_nonblocking(true)?;
    socket.bind(&addr.into())?;
    UdpSocket::from_std(socket.into())
}
