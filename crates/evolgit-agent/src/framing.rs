//! Newline-delimited framing: one JSON-RPC message per line.

use std::io::{self, BufRead, Write};

use crate::protocol::Response;

/// Maximum length of one request line in bytes, excluding the line
/// terminator (`\n` or `\r\n`).
pub const MAX_LINE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Eq, PartialEq)]
pub enum Frame {
    /// A non-blank line, terminator removed.
    Line(String),
    /// The line was longer than [`MAX_LINE_BYTES`]; it was discarded.
    Oversize,
    /// The line was not valid UTF-8; it was discarded.
    InvalidUtf8,
    /// End of input.
    Eof,
}

/// Reads the next frame. Blank lines are skipped. An unterminated last line
/// is returned as a frame. Never buffers more than [`MAX_LINE_BYTES`] + 1
/// bytes of one line.
pub fn read_frame<R: BufRead>(reader: &mut R) -> io::Result<Frame> {
    let mut line: Vec<u8> = Vec::new();
    let mut oversize = false;
    loop {
        let available = match reader.fill_buf() {
            Ok(available) => available,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if available.is_empty() {
            return Ok(finish(&line, oversize, false).unwrap_or(Frame::Eof));
        }

        let newline = available.iter().position(|byte| *byte == b'\n');
        let chunk = &available[..newline.unwrap_or(available.len())];
        let used = chunk.len() + usize::from(newline.is_some());
        if !oversize {
            // One extra byte of room for a `\r` that precedes the `\n`.
            if line.len() + chunk.len() > MAX_LINE_BYTES + 1 {
                oversize = true;
                line = Vec::new();
            } else {
                line.extend_from_slice(chunk);
            }
        }
        reader.consume(used);

        if newline.is_some() {
            match finish(&line, oversize, true) {
                Some(frame) => return Ok(frame),
                None => {
                    line.clear();
                    oversize = false;
                }
            }
        }
    }
}

/// Turns the bytes of one line into a frame; `None` for a blank line.
fn finish(line: &[u8], oversize: bool, terminated: bool) -> Option<Frame> {
    if oversize {
        return Some(Frame::Oversize);
    }
    let line = line
        .strip_suffix(b"\r")
        .filter(|_| terminated)
        .unwrap_or(line);
    if line.len() > MAX_LINE_BYTES {
        return Some(Frame::Oversize);
    }
    if line.iter().all(u8::is_ascii_whitespace) {
        return None;
    }
    Some(match std::str::from_utf8(line) {
        Ok(text) => Frame::Line(text.to_owned()),
        Err(_) => Frame::InvalidUtf8,
    })
}

/// Writes the response as one line and flushes.
pub fn write_response<W: Write>(writer: &mut W, response: &Response) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(response).map_err(io::Error::other)?;
    bytes.push(b'\n');
    writer.write_all(&bytes)?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Id, RpcError};
    use serde_json::json;
    use std::io::{BufReader, Cursor, Read};

    fn frames(input: &[u8]) -> Vec<Frame> {
        let mut reader = Cursor::new(input.to_vec());
        let mut out = Vec::new();
        loop {
            let frame = read_frame(&mut reader).unwrap();
            let done = frame == Frame::Eof;
            out.push(frame);
            if done {
                return out;
            }
        }
    }

    fn line(text: &str) -> Frame {
        Frame::Line(text.to_owned())
    }

    #[test]
    fn single_line() {
        assert_eq!(frames(b"{\"a\":1}\n"), vec![line("{\"a\":1}"), Frame::Eof]);
    }

    #[test]
    fn multiple_lines() {
        assert_eq!(
            frames(b"one\ntwo\nthree\n"),
            vec![line("one"), line("two"), line("three"), Frame::Eof]
        );
    }

    #[test]
    fn crlf_is_tolerated() {
        assert_eq!(
            frames(b"one\r\ntwo\r\n"),
            vec![line("one"), line("two"), Frame::Eof]
        );
    }

    #[test]
    fn blank_lines_are_ignored() {
        assert_eq!(
            frames(b"\n\r\n  \t\none\n\n"),
            vec![line("one"), Frame::Eof]
        );
    }

    #[test]
    fn eof_on_empty_input() {
        assert_eq!(frames(b""), vec![Frame::Eof]);
    }

    #[test]
    fn eof_mid_line_returns_the_partial_line_then_eof() {
        assert_eq!(
            frames(b"one\ntw"),
            vec![line("one"), line("tw"), Frame::Eof]
        );
    }

    #[test]
    fn invalid_utf8_is_reported_and_the_next_line_is_served() {
        assert_eq!(
            frames(b"\xff\xfe\nok\n"),
            vec![Frame::InvalidUtf8, line("ok"), Frame::Eof]
        );
    }

    #[test]
    fn line_of_exactly_the_maximum_is_accepted() {
        let mut input = vec![b'a'; MAX_LINE_BYTES];
        input.extend_from_slice(b"\r\nnext\n");
        let got = frames(&input);
        assert_eq!(got[0], Frame::Line("a".repeat(MAX_LINE_BYTES)));
        assert_eq!(got[1], line("next"));
    }

    #[test]
    fn trailing_cr_is_stripped_only_when_a_newline_terminated_the_line() {
        assert_eq!(frames(b"one\r"), vec![line("one\r"), Frame::Eof]);
        let mut input = vec![b'a'; MAX_LINE_BYTES];
        input.push(b'\r');
        assert_eq!(frames(&input), vec![Frame::Oversize, Frame::Eof]);
    }

    #[test]
    fn line_one_byte_over_the_maximum_is_oversize_and_the_next_line_is_served() {
        for terminator in [&b"\n"[..], b"\r\n"] {
            let mut input = vec![b'a'; MAX_LINE_BYTES + 1];
            input.extend_from_slice(terminator);
            input.extend_from_slice(b"next\n");
            assert_eq!(
                frames(&input),
                vec![Frame::Oversize, line("next"), Frame::Eof]
            );
        }
    }

    #[test]
    fn very_long_line_is_discarded_through_a_tiny_buffer() {
        let mut input = vec![b'a'; 5 * MAX_LINE_BYTES];
        input.extend_from_slice(b"\nnext\n");
        let mut reader = BufReader::with_capacity(7, Cursor::new(input));
        assert_eq!(read_frame(&mut reader).unwrap(), Frame::Oversize);
        assert_eq!(read_frame(&mut reader).unwrap(), line("next"));
        assert_eq!(read_frame(&mut reader).unwrap(), Frame::Eof);
    }

    #[test]
    fn unterminated_oversize_line_at_eof_is_oversize() {
        let input = vec![b'a'; MAX_LINE_BYTES + 10];
        assert_eq!(frames(&input), vec![Frame::Oversize, Frame::Eof]);
    }

    #[test]
    fn interrupted_reads_are_retried() {
        struct Flaky {
            interrupted: bool,
            inner: Cursor<Vec<u8>>,
        }
        impl Read for Flaky {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.inner.read(buf)
            }
        }
        impl BufRead for Flaky {
            fn fill_buf(&mut self) -> io::Result<&[u8]> {
                if !self.interrupted {
                    self.interrupted = true;
                    return Err(io::ErrorKind::Interrupted.into());
                }
                self.inner.fill_buf()
            }
            fn consume(&mut self, amount: usize) {
                self.inner.consume(amount);
            }
        }
        let mut reader = Flaky {
            interrupted: false,
            inner: Cursor::new(b"one\n".to_vec()),
        };
        assert_eq!(read_frame(&mut reader).unwrap(), line("one"));
    }

    #[test]
    fn response_is_one_flushed_line() {
        struct Spy {
            bytes: Vec<u8>,
            flushes: usize,
        }
        impl Write for Spy {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.bytes.extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                self.flushes += 1;
                Ok(())
            }
        }
        let mut spy = Spy {
            bytes: Vec::new(),
            flushes: 0,
        };
        write_response(
            &mut spy,
            &Response::success(Id::Number(1), json!({"ok": true})),
        )
        .unwrap();
        write_response(
            &mut spy,
            &Response::failure(None, RpcError::parse_error("x")),
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(spy.bytes).unwrap(),
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"ok\":true}}\n\
             {\"jsonrpc\":\"2.0\",\"id\":null,\"error\":{\"code\":-32700,\"message\":\"x\"}}\n"
        );
        assert_eq!(spy.flushes, 2);
    }
}
