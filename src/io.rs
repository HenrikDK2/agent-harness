//! What a command says, held in the order it says it: stream 1 or 2 and the bytes.

use std::io::Write;

#[derive(Default)]
pub struct Out {
    pub parts: Vec<(u8, Vec<u8>)>,
}

impl Out {
    fn add(&mut self, stream: u8, text: &[u8]) {
        match self.parts.last_mut() {
            Some((last, held)) if *last == stream => held.extend_from_slice(text),
            _ => self.parts.push((stream, text.to_vec())),
        }
    }

    pub fn raw(&mut self, text: &[u8]) {
        self.add(1, text);
    }

    pub fn line(&mut self, text: impl AsRef<[u8]>) {
        self.add(1, text.as_ref());
        self.add(1, b"\n");
    }

    pub fn error(&mut self, text: impl AsRef<[u8]>) {
        self.add(2, text.as_ref());
        self.add(2, b"\n");
    }

    pub fn print(&self) {
        for (stream, text) in &self.parts {
            print_to(*stream, text);
        }
    }
}

pub fn print_to(stream: u8, text: &[u8]) {
    let _ = match stream {
        1 => std::io::stdout().write_all(text).and_then(|()| std::io::stdout().flush()),
        _ => std::io::stderr().write_all(text),
    };
}
