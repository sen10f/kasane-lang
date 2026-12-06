use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

pub fn loopback_len(msg: &str) -> usize {
    let run = || -> std::io::Result<usize> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let mut tx = TcpStream::connect(("127.0.0.1", port))?;
        let (mut rx, _) = listener.accept()?;
        tx.write_all(msg.as_bytes())?;
        drop(tx);
        let mut buf = [0u8; 64];
        let mut total = 0;
        loop {
            let n = rx.read(&mut buf)?;
            if n == 0 {
                return Ok(total);
            }
            total += n;
        }
    };
    run().unwrap_or(0)
}
