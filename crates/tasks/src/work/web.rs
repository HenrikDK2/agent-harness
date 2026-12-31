//! Getting one small thing from the web while the caller may still stop it.

use agent_web::{kind, Settings, WAIT};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;

use super::{Caller, Error, Result};

/// Bytes. No more than this is fetched.
pub const LIMIT: u64 = 30_000_000;
fn fault<T>(why: impl std::fmt::Display) -> Result<T> {
    Err(Error::Fault(why.to_string()))
}

/// `%20` and the like.
pub fn decoded(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let (mut found, mut at) = (Vec::new(), 0);
    while at < bytes.len() {
        let code = (bytes[at] == b'%').then(|| text.get(at + 1..at + 3)).flatten().and_then(|hex| u8::from_str_radix(hex, 16).ok());
        found.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    found
}

/// As `base64.decodebytes`: what is no letter of it is passed over.
fn base64(text: &[u8]) -> Vec<u8> {
    let (mut found, mut held, mut bits) = (Vec::new(), 0u32, 0);
    for &byte in text {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        held = (held << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            found.push((held >> bits) as u8);
        }
    }
    found
}

/// The kind and the bytes at this address, one byte more than `LIMIT` at most.
pub fn get(caller: &Caller, url: &str) -> Result<(String, Vec<u8>)> {
    if let Some(rest) = url.strip_prefix("data:") {
        let Some((about, data)) = rest.split_once(',') else { return fault("Bad data URL") };
        let data = decoded(data);
        return Ok((kind(about), if about.ends_with(";base64") { base64(&data) } else { data }));
    }
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return fault(format!("unknown url type: '{url}'"));
    }
    let settings = Settings::of(|name| caller.var_os(name).map(Into::into), &caller.path("."));
    let (mut ticks, tick) = io::pipe()?;
    let address = url.to_string();
    let asked = std::thread::spawn(move || ask(&settings, address, tick));
    let mut waited = [ticks.as_raw_fd(), super::signal_fd()].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
    let mut patience = -1; // Until the answer begins, each step has its own limit.
    loop {
        // A thread that is left behind ends with this process.
        super::stopped()?;
        match unsafe { libc::poll(waited.as_mut_ptr(), 2, patience) } {
            0 => return fault("timed out"),
            found if found > 0 && waited[0].revents != 0 => {
                if ticks.read(&mut [0; 64])? == 0 {
                    break;
                }
                patience = WAIT.as_millis() as i32;
            }
            _ => {}
        }
    }
    match asked.join() {
        Ok(answer) => answer.or_else(fault),
        Err(_) => fault("the request ended without an answer"),
    }
}

/// In a thread of its own. Each byte written to `tick` says that something came.
fn ask(settings: &Settings, address: String, mut tick: io::PipeWriter) -> std::result::Result<(String, Vec<u8>), String> {
    let answer = agent_web::open(settings, address, 0)?;
    let (mut data, mut part) = (Vec::new(), vec![0; 64 * 1024]);
    let mut body = answer.body.take(LIMIT + 1);
    loop {
        tick.write_all(b".").map_err(|why| why.to_string())?;
        match body.read(&mut part).map_err(|why| why.to_string())? {
            0 => return Ok((answer.kind, data)),
            read => data.extend_from_slice(&part[..read]),
        }
    }
}
