//! Bounded newline framing for the agent's responses.

use std::io::{self, BufRead};

#[derive(Debug, Eq, PartialEq)]
pub enum Line {
    /// The stream ended, possibly in the middle of a line.
    Eof,
    /// One line without its terminator.
    Text(Vec<u8>),
    /// The line is longer than the limit; the rest of the stream is not trusted.
    Oversize,
}

/// Reads one `\n`-terminated line of at most `max` bytes (terminator excluded)
/// without buffering more than `max + 2` bytes.
pub fn read_line<R: BufRead>(reader: &mut R, max: usize) -> io::Result<Line> {
    let mut line = Vec::new();
    io::Read::take(&mut *reader, max as u64 + 2).read_until(b'\n', &mut line)?;
    Ok(if line.len() > max + 1 {
        Line::Oversize
    } else if line.last() == Some(&b'\n') {
        line.pop();
        Line::Text(line)
    } else {
        // No terminator within the limit: the stream ended mid-line.
        Line::Eof
    })
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::{read_line, Line};

    #[test]
    fn reads_lines_in_order_without_the_terminator() {
        let mut reader = Cursor::new(b"one\ntwo\n\nthree\n".to_vec());
        for expected in ["one", "two", "", "three"] {
            assert_eq!(
                read_line(&mut reader, 16).unwrap(),
                Line::Text(expected.into())
            );
        }
        assert_eq!(read_line(&mut reader, 16).unwrap(), Line::Eof);
    }

    #[test]
    fn a_line_cut_by_eof_is_eof() {
        let mut reader = Cursor::new(b"partial".to_vec());
        assert_eq!(read_line(&mut reader, 16).unwrap(), Line::Eof);
    }

    #[test]
    fn the_limit_is_exact() {
        let mut at_limit = Cursor::new(b"12345\n".to_vec());
        assert_eq!(
            read_line(&mut at_limit, 5).unwrap(),
            Line::Text(b"12345".to_vec())
        );
        let mut over = Cursor::new(b"123456\n".to_vec());
        assert_eq!(read_line(&mut over, 5).unwrap(), Line::Oversize);
        let mut endless = Cursor::new(vec![b'x'; 100]);
        assert_eq!(read_line(&mut endless, 5).unwrap(), Line::Oversize);
    }
}
