//! Live updates for open pages. Each stream has its own thread, so a page
//! left open never takes one of the request threads.
use super::*;
use std::io::Write;
use std::sync::atomic::AtomicUsize;

const MAX_STREAMS: usize = 16;
static STREAMS: AtomicUsize = AtomicUsize::new(0);

pub fn open(req: tiny_http::Request) {
    let refuse = |req: tiny_http::Request, code: u16| {
        let _ = req.respond(tiny_http::Response::empty(code));
    };
    if !local_host(&req) {
        return refuse(req, 403);
    }
    if STREAMS.fetch_add(1, Ordering::AcqRel) >= MAX_STREAMS {
        STREAMS.fetch_sub(1, Ordering::AcqRel);
        return refuse(req, 503);
    }
    thread::spawn(move || {
        // A failed write means that the page has gone.
        let _ = stream(req.into_writer());
        STREAMS.fetch_sub(1, Ordering::AcqRel);
    });
}

fn stream(mut out: impl Write) -> Result<()> {
    write!(
        out,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n\
         retry: 3000\n\n"
    )?;
    let mut last = String::new();
    let mut quiet = 0;
    loop {
        let state = health()?;
        if state != last {
            write!(out, "data: {state}\n\n")?;
            out.flush()?;
            last = state;
            quiet = 0;
        } else {
            quiet += 1;
            if quiet == 40 {
                write!(out, ":\n\n")?;
                out.flush()?;
                quiet = 0;
            }
        }
        thread::sleep(Duration::from_millis(400));
    }
}
