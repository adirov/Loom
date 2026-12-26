use crate::Error;

pub(crate) struct Bits<'a> {
    pub(crate) bytes: &'a [u8],
    pub(crate) position: usize,
    end: usize,
}

impl<'a> Bits<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Result<Self, Error> {
        Ok(Self {
            bytes,
            position: 0,
            end: bytes.len().checked_mul(8).ok_or(Error::LimitExceeded)?,
        })
    }

    pub(crate) fn require(&self, length: usize) -> Result<(), Error> {
        if self.position <= self.end && length <= self.end - self.position {
            Ok(())
        } else {
            Err(Error::Truncated)
        }
    }

    pub(crate) fn read(&mut self, count: u32) -> u64 {
        let window = self.window();
        self.position = self.position.saturating_add(count as usize);
        window.checked_shr(64 - count).unwrap_or(0)
    }

    pub(crate) fn window(&self) -> u64 {
        let start = self.position / 8;
        let available = self.bytes.get(start..).unwrap_or_default();
        let word = if let Some(word) = available.first_chunk::<8>() {
            u64::from_be_bytes(*word)
        } else {
            let mut padded = [0; 8];
            padded[..available.len()].copy_from_slice(available);
            u64::from_be_bytes(padded)
        };
        word << (self.position % 8)
    }

    pub(crate) fn skip(&mut self, bits: usize) {
        self.position = self.position.saturating_add(bits);
    }

    pub(crate) fn signed(&mut self, count: u32) -> i32 {
        if count == 0 {
            return 0;
        }
        ((self.read(count) << (64 - count)) as i64 >> (64 - count)) as i32
    }

    pub(crate) fn zeros(&mut self) -> Result<usize, Error> {
        let start = self.position;
        while self.position < self.end {
            let old = self.position;
            let count = (self.end - old).min(32) as u32;
            let word = self.read(count);
            if word != 0 {
                let leading = word.leading_zeros() - (64 - count);
                self.position = old + leading as usize + 1;
                return Ok(self.position - start - 1);
            }
        }
        Err(Error::Truncated)
    }
}
