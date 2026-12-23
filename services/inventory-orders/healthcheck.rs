//! Check the local HTTP endpoint from the distroless runtime.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

fn healthy(line: &str) -> bool {
    let mut fields = line.split_ascii_whitespace();
    matches!(fields.next(), Some("HTTP/1.0" | "HTTP/1.1")) && fields.next() == Some("200")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port = std::env::var("PORT")?.parse::<u16>()?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let timeout = Duration::from_secs(2);
    let mut socket = TcpStream::connect_timeout(&address, timeout)?;
    socket.set_read_timeout(Some(timeout))?;
    socket.set_write_timeout(Some(timeout))?;
    write!(
        socket,
        "GET /health HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
    )?;

    let mut status = String::new();
    BufReader::new(socket.take(512)).read_line(&mut status)?;
    if !healthy(&status) {
        return Err("health endpoint did not return HTTP 200".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_http_ok_is_healthy() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        let ok = super::healthy("HTTP/1.1 200 OK\r\n");
        let unavailable = super::healthy("HTTP/1.1 503 Service Unavailable\r\n");
        let invalid_code = super::healthy("HTTP/1.1 2000");
        let empty = super::healthy("");

        // Assert
        assert!(ok);
        assert!(!unavailable);
        assert!(!invalid_code);
        assert!(!empty);
    }
}
