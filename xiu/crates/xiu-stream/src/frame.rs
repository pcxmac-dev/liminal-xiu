//! Frames (design §4.4): a u32 length, big-endian, counting the type byte and the payload (1 to [`FRAME_MAX`]),
//! then the type byte, then the payload.

use crate::Refused;

/// The largest frame: its type byte and payload together (design §4.4: "a u32 length (at most 1 MiB)").
pub const FRAME_MAX: usize = 1024 * 1024;

/// The bytes of one frame. The payload must be under [`FRAME_MAX`]: the messages' encoders keep theirs there (bytes
/// in frames of 64 KiB, texts and lists capped; review m5).
pub fn encode(ty: u8, payload: &[u8]) -> Vec<u8> {
    debug_assert!(
        payload.len() < FRAME_MAX,
        "a payload past the frame's limit"
    );
    let mut out = Vec::with_capacity(5 + payload.len());
    out.extend_from_slice(&(1 + payload.len() as u32).to_be_bytes());
    out.push(ty);
    out.extend_from_slice(payload);
    out
}

/// Takes the stream's bytes as they come, in any cuts, and gives whole frames. A length out of bounds refuses the
/// stream at once, before its payload is waited for or kept.
#[derive(Debug, Default)]
pub struct Reader {
    buf: Vec<u8>,
    /// Where the next frame starts in `buf` (bytes before it are consumed and dropped in batches).
    at: usize,
    /// The first refusal, said again by every later call (review m17).
    refused: Option<Refused>,
}

impl Reader {
    pub fn new() -> Self {
        Self::default()
    }

    /// More bytes of the stream.
    pub fn push(&mut self, bytes: &[u8]) {
        if self.at > 0 && self.at * 2 >= self.buf.len() {
            self.buf.drain(..self.at);
            self.at = 0;
        }
        self.buf.extend_from_slice(bytes);
    }

    /// The next whole frame (its type and payload), `None` until one is whole. After a refusal it refuses again.
    pub fn next_frame(&mut self) -> Result<Option<(u8, Vec<u8>)>, Refused> {
        if let Some(why) = &self.refused {
            return Err(why.clone());
        }
        let rest = &self.buf[self.at..];
        if rest.len() < 4 {
            return Ok(None);
        }
        let len = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        if len == 0 || len > FRAME_MAX {
            self.refused = Some(Refused::Length(len as u64));
            return Err(Refused::Length(len as u64));
        }
        if rest.len() < 4 + len {
            return Ok(None);
        }
        let ty = rest[4];
        let payload = rest[5..4 + len].to_vec();
        self.at += 4 + len;
        Ok(Some((ty, payload)))
    }

    /// Bytes held that are not yet a whole frame.
    pub fn pending(&self) -> usize {
        self.buf.len() - self.at
    }
}

/// The most a text of a message carries: a longer one is cut at a character's start.
pub const TEXT_MAX: usize = 4096;
/// The most items a list of a message carries (a `busy` list says how many more ran).
pub const LIST_MAX: usize = 200;

/// `v` cut to at most `max` bytes, at a character's start.
pub fn capped(v: &str, max: usize) -> &str {
    if v.len() <= max {
        return v;
    }
    let mut end = max;
    while !v.is_char_boundary(end) {
        end -= 1;
    }
    &v[..end]
}

/// A payload's writer: big-endian integers, and bytes and text each after a u32 length.
#[derive(Debug, Default)]
pub struct Put(pub Vec<u8>);

impl Put {
    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    pub fn u16(&mut self, v: u16) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn u32(&mut self, v: u32) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn i32(&mut self, v: i32) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn bytes(&mut self, v: &[u8]) -> &mut Self {
        self.u32(v.len() as u32);
        self.0.extend_from_slice(v);
        self
    }
    /// A text, cut to [`TEXT_MAX`] bytes at a character's start (so no message passes the frame's limit).
    pub fn text(&mut self, v: &str) -> &mut Self {
        self.bytes(capped(v, TEXT_MAX).as_bytes())
    }
    /// A list of texts: a u16 count, then each; at most [`LIST_MAX`] of them.
    pub fn texts(&mut self, v: &[String]) -> &mut Self {
        self.u16(v.len().min(LIST_MAX) as u16);
        for s in v.iter().take(LIST_MAX) {
            self.text(s);
        }
        self
    }
}

/// A payload's reader, the counterpart of [`Put`]; every read is checked against what is left.
#[derive(Debug)]
pub struct Get<'a> {
    rest: &'a [u8],
    ty: u8,
}

impl<'a> Get<'a> {
    pub fn new(ty: u8, payload: &'a [u8]) -> Self {
        Self { rest: payload, ty }
    }

    fn take(&mut self, n: usize, what: &'static str) -> Result<&'a [u8], Refused> {
        if self.rest.len() < n {
            return Err(Refused::Malformed(self.ty, what));
        }
        let (head, tail) = self.rest.split_at(n);
        self.rest = tail;
        Ok(head)
    }

    pub fn u8(&mut self) -> Result<u8, Refused> {
        Ok(self.take(1, "short")?[0])
    }
    pub fn u16(&mut self) -> Result<u16, Refused> {
        let b = self.take(2, "short")?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    pub fn u32(&mut self) -> Result<u32, Refused> {
        let b = self.take(4, "short")?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    pub fn i32(&mut self) -> Result<i32, Refused> {
        Ok(self.u32()? as i32)
    }
    pub fn bytes(&mut self) -> Result<Vec<u8>, Refused> {
        let n = self.u32()? as usize;
        Ok(self.take(n, "a length past the payload")?.to_vec())
    }
    pub fn text(&mut self) -> Result<String, Refused> {
        String::from_utf8(self.bytes()?).map_err(|_| Refused::Malformed(self.ty, "text not UTF-8"))
    }
    pub fn texts(&mut self) -> Result<Vec<String>, Refused> {
        let n = self.u16()? as usize;
        (0..n).map(|_| self.text()).collect()
    }
    /// The payload must be read to its end: extra bytes refuse it.
    pub fn end(&self) -> Result<(), Refused> {
        if self.rest.is_empty() {
            Ok(())
        } else {
            Err(Refused::Malformed(self.ty, "bytes past its end"))
        }
    }
    /// What is left, taken whole (a payload that ends in raw bytes).
    pub fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_its_length_its_type_and_its_payload() {
        assert_eq!(encode(0x02, b"ab"), [0, 0, 0, 3, 0x02, b'a', b'b']);
        assert_eq!(encode(0x87, b""), [0, 0, 0, 1, 0x87]);
    }

    #[test]
    fn frames_come_whole_whatever_the_cuts() {
        let mut stream = encode(0x02, b"hello");
        stream.extend(encode(0x87, b""));
        stream.extend(encode(0x04, &[7; 300]));
        for cut in 1..stream.len() {
            let mut r = Reader::new();
            let mut got = Vec::new();
            for piece in stream.chunks(cut) {
                r.push(piece);
                while let Some(f) = r.next_frame().unwrap() {
                    got.push(f);
                }
            }
            assert_eq!(
                got,
                [
                    (0x02, b"hello".to_vec()),
                    (0x87, vec![]),
                    (0x04, vec![7; 300])
                ],
                "cut {cut}"
            );
            assert_eq!(r.pending(), 0);
        }
    }

    #[test]
    fn a_length_of_nothing_or_past_one_mib_refuses_the_stream_at_once() {
        let mut r = Reader::new();
        r.push(&[0, 0, 0, 0, 1]);
        assert_eq!(r.next_frame(), Err(Refused::Length(0)));
        assert!(r.next_frame().is_err(), "a refused stream stays refused");
        let mut r = Reader::new();
        r.push(&(FRAME_MAX as u32 + 1).to_be_bytes());
        // refused on the length alone, before any payload arrives or is kept
        assert_eq!(r.next_frame(), Err(Refused::Length(FRAME_MAX as u64 + 1)));
        // asked again, it says the same reason, never a length of 0 that was not sent (review m17)
        assert_eq!(r.next_frame(), Err(Refused::Length(FRAME_MAX as u64 + 1)));
        let mut r = Reader::new();
        let mut at_max = (FRAME_MAX as u32).to_be_bytes().to_vec();
        at_max.push(0x02);
        at_max.extend(vec![0; FRAME_MAX - 1]);
        r.push(&at_max);
        assert_eq!(r.next_frame().unwrap().unwrap().1.len(), FRAME_MAX - 1);
    }

    #[test]
    fn a_payload_is_read_within_its_bounds() {
        let mut p = Put::default();
        p.u16(1).text("é").bytes(&[1, 2]).i32(-5);
        let mut g = Get::new(9, &p.0);
        assert_eq!(g.u16(), Ok(1));
        assert_eq!(g.text().as_deref(), Ok("é"));
        assert_eq!(g.bytes(), Ok(vec![1, 2]));
        assert_eq!(g.i32(), Ok(-5));
        assert_eq!(g.end(), Ok(()));
        // a length that runs past the payload, text that is not UTF-8, bytes left over
        let mut g = Get::new(9, &[0, 0, 0, 9, 1]);
        assert!(matches!(g.bytes(), Err(Refused::Malformed(9, _))));
        let mut g = Get::new(9, &[0, 0, 0, 1, 0xFF]);
        assert!(g.text().is_err());
        let g = Get::new(9, &[1]);
        assert!(g.end().is_err());
    }

    #[test]
    fn a_text_is_cut_at_a_characters_start() {
        assert_eq!(capped("abc", 5), "abc");
        assert_eq!(capped("aé", 2), "a");
        let long = "é".repeat(TEXT_MAX);
        let mut p = Put::default();
        p.text(&long);
        assert_eq!(p.0.len(), 4 + TEXT_MAX);
        let mut g = Get::new(9, &p.0);
        assert!(g.text().is_ok(), "cut inside a character");
    }
}
