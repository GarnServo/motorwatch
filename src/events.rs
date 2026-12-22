//! Live updates for open pages. Each stream has its own thread, so a page
//! left open never takes one of the request threads.
use super::*;
use std::io::Write;
use std::{collections::VecDeque, sync::atomic::AtomicU64};

const MAX_STREAMS: usize = 16;
static NEXT: AtomicU64 = AtomicU64::new(0);
// The open streams, oldest first.
static STREAMS: Mutex<VecDeque<u64>> = Mutex::new(VecDeque::new());

pub fn open(req: tiny_http::Request) {
    if !local_host(&req) {
        let _ = req.respond(tiny_http::Response::empty(403));
        return;
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    {
        // The newest page always gets a stream. A browser stops asking once it
        // is refused, but it reopens a stream that ends.
        let mut streams = STREAMS.lock().unwrap();
        if streams.len() == MAX_STREAMS {
            streams.pop_front();
        }
        streams.push_back(id);
    }
    thread::spawn(move || {
        // A failed write means that the page has gone.
        let _ = stream(req.into_writer(), id);
        STREAMS.lock().unwrap().retain(|other| *other != id);
    });
}

fn stream(mut out: impl Write, id: u64) -> Result<()> {
    // Chunks let the server end the stream. Dropping the writer keeps the
    // connection open, and the page would wait on it forever.
    write!(
        out,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\
         Transfer-Encoding: chunked\r\n\r\n"
    )?;
    let mut send = |text: &str| -> Result<()> {
        write!(out, "{:x}\r\n{text}\r\n", text.len())?;
        Ok(out.flush()?)
    };
    send("retry: 3000\n\n")?;
    let mut last = String::new();
    let mut quiet = 0;
    while STREAMS.lock().unwrap().contains(&id) {
        let state = health()?;
        if state != last {
            send(&format!("data: {state}\n\n"))?;
            last = state;
            quiet = 0;
        } else {
            quiet += 1;
            // Often enough to notice a closed page within a few seconds.
            if quiet == 5 {
                send(":\n\n")?;
                quiet = 0;
            }
        }
        thread::sleep(Duration::from_millis(400));
    }
    // An empty chunk marks the end.
    send("")
}
