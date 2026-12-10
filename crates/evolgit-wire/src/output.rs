//! The output a long-running operation streams: whole characters only (a
//! character split between two reads is held until its end arrives), numbered in
//! order, and capped. Shared by the commit editor and the clone, which report the
//! same bytes as their own events.

use evolgit_git::{OutputChunk, OutputStream};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OutputStreamDto {
    Stdout,
    Stderr,
}

/// One piece of streamed output: the text so far, or the note that streaming stopped.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StreamedOutputDto {
    Output {
        /// Counts the output events of this operation from 0.
        seq: u64,
        stream: OutputStreamDto,
        text: String,
    },
    /// Streaming stopped after this many bytes; a failed operation still carries
    /// the tail of the output.
    OutputCapped { limit_bytes: usize },
}

/// Most bytes of output text streamed per operation (as sent, not as read); the
/// rest is dropped (the retained tail of a failed operation still has the end).
pub const MAX_STREAMED_OUTPUT_BYTES: usize = 1024 * 1024;

/// Turns the runner's chunks into events: whole characters only, numbered in
/// order, and capped.
pub struct OutputRelay {
    cap: usize,
    sent: usize,
    seq: u64,
    capped: bool,
    /// An incomplete character at the end of each stream so far.
    pending: [Vec<u8>; 2],
}

impl Default for OutputRelay {
    fn default() -> Self {
        Self::new()
    }
}

impl OutputRelay {
    pub fn new() -> Self {
        Self::with_cap(MAX_STREAMED_OUTPUT_BYTES)
    }

    pub fn with_cap(cap: usize) -> Self {
        Self {
            cap,
            sent: 0,
            seq: 0,
            capped: false,
            pending: [Vec::new(), Vec::new()],
        }
    }

    pub fn push(&mut self, chunk: OutputChunk) -> Vec<StreamedOutputDto> {
        if self.capped {
            return Vec::new();
        }
        let slot = Self::slot(chunk.stream);
        let mut bytes = std::mem::take(&mut self.pending[slot]);
        bytes.extend_from_slice(&chunk.bytes);
        let (text, rest) = split_text(&bytes);
        self.pending[slot] = rest;
        let mut events = Vec::new();
        self.output(&mut events, chunk.stream, text);
        events
    }

    /// The characters still held when the process ended, which will never be completed.
    pub fn finish(&mut self) -> Vec<StreamedOutputDto> {
        let mut events = Vec::new();
        for stream in [OutputStream::Stdout, OutputStream::Stderr] {
            let bytes = std::mem::take(&mut self.pending[Self::slot(stream)]);
            let text = String::from_utf8_lossy(&bytes).into_owned();
            self.output(&mut events, stream, text);
        }
        events
    }

    fn slot(stream: OutputStream) -> usize {
        match stream {
            OutputStream::Stdout => 0,
            OutputStream::Stderr => 1,
        }
    }

    /// Sends `text` as far as the cap allows. The cap counts the bytes of the text sent (a
    /// replacement character is 3), cut at a character boundary.
    fn output(
        &mut self,
        events: &mut Vec<StreamedOutputDto>,
        stream: OutputStream,
        mut text: String,
    ) {
        if self.capped || text.is_empty() {
            return;
        }
        let room = self.cap - self.sent;
        if text.len() > room {
            let mut end = room;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            self.capped = true;
            self.pending = [Vec::new(), Vec::new()];
        }
        self.sent += text.len();
        if !text.is_empty() {
            events.push(StreamedOutputDto::Output {
                seq: self.seq,
                stream: match stream {
                    OutputStream::Stdout => OutputStreamDto::Stdout,
                    OutputStream::Stderr => OutputStreamDto::Stderr,
                },
                text,
            });
            self.seq += 1;
        }
        if self.capped {
            events.push(StreamedOutputDto::OutputCapped {
                limit_bytes: self.cap,
            });
        }
    }
}

/// The text of `bytes` (invalid sequences become U+FFFD) and an incomplete
/// character at its end, if any.
fn split_text(bytes: &[u8]) -> (String, Vec<u8>) {
    let mut text = String::new();
    let mut rest = bytes;
    loop {
        match std::str::from_utf8(rest) {
            Ok(valid) => {
                text.push_str(valid);
                return (text, Vec::new());
            }
            Err(error) => {
                let (valid, after) = rest.split_at(error.valid_up_to());
                text.push_str(&String::from_utf8_lossy(valid));
                match error.error_len() {
                    Some(length) => {
                        text.push('\u{fffd}');
                        rest = &after[length..];
                    }
                    None => return (text, after.to_vec()),
                }
            }
        }
    }
}
