use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};
fn probe(count: usize) {
    for sample in 1..=count {
        let begin = Instant::now();
        let mut stream = TcpStream::connect("127.0.0.1:5011").unwrap();
        let connected = begin.elapsed();
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        stream
            .write_all(b"GET /api/deals HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .unwrap();
        let first_start = Instant::now();
        let mut response = Vec::new();
        let mut buf = [0u8; 8192];
        let mut first = None;
        let (header_end, body_start, expected, status, server_timing);
        loop {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                panic!("EOF before complete response")
            }
            if first.is_none() {
                first = Some(first_start.elapsed())
            }
            response.extend_from_slice(&buf[..n]);
            if let Some(end) = response
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
                .map(|p| p + 4)
            {
                let headers = String::from_utf8_lossy(&response[..end]);
                status = headers.lines().next().unwrap_or("").to_string();
                expected = headers
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|v| v.trim().parse::<usize>().ok())
                    })
                    .expect("Content-Length missing");
                server_timing = headers
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("server-timing:"))
                    .unwrap_or("Server-Timing: missing")
                    .trim()
                    .to_string();
                header_end = end;
                body_start = Instant::now();
                break;
            }
        }
        let mut eof_at = None;
        loop {
            if response.len() >= header_end + expected {
                eof_at = Some(body_start.elapsed());
            }
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            response.extend_from_slice(&buf[..n]);
        }
        let body = &response[header_end..];
        let body_ms = eof_at.expect("body incomplete").as_secs_f64() * 1000.0;
        let eof_ms = body_start.elapsed().as_secs_f64() * 1000.0;
        assert!(status.contains(" 200 "), "HTTP status: {status}");
        assert_eq!(body.len(), expected, "Content-Length mismatch");
        let text = String::from_utf8_lossy(body);
        assert!(
            serde_json::from_str::<serde_json::Value>(&text).unwrap()["total"] == 9774,
            "unexpected deals total"
        );
        println!(
            "sample={sample} connect_ms={:.3} first_byte_ms={:.3} body_ms={:.3} close_gap_ms={:.3} bytes={} {server_timing}",
            connected.as_secs_f64() * 1000.0,
            first.unwrap().as_secs_f64() * 1000.0,
            body_ms,
            eof_ms - body_ms,
            body.len()
        );
    }
}
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--probe") {
        probe(args.get(1).and_then(|v| v.parse().ok()).unwrap_or(5));
        return;
    }
    let db = rusqlite::Connection::open("/data/motorwatch.db").unwrap();
    for sql in args {
        if sql.starts_with("EXPLAIN") {
            let mut s = db.prepare(&sql).unwrap();
            for row in s.query_map([], |row| row.get::<_, String>(3)).unwrap() {
                println!("{}", row.unwrap())
            }
        } else {
            db.execute_batch(&sql).unwrap()
        }
    }
}
