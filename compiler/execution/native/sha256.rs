//! Bounded SHA-256 for the frozen fixture, at most 64 KiB of plan bytes, and
//! coordinator product inputs under a separately selected finite byte bound.
//! No hash grants approval: approval is retained separately by the compiler.

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const INITIAL: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

// Both callers supply exactly one complete SHA-256 block. This is a digest
// primitive only: neither a digest nor an input-size check grants authority.
fn compress(h: &mut [u32; 8], chunk: &[u8]) {
    compress_with_scratch(h, chunk, &mut [0; 64]);
}

fn compress_with_scratch(h: &mut [u32; 8], chunk: &[u8], w: &mut [u32; 64]) {
    for (word, bytes) in w[..16].iter_mut().zip(chunk.chunks_exact(4)) {
        *word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    }
    for i in 16..64 {
        let a = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let b = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(a)
            .wrapping_add(w[i - 7])
            .wrapping_add(b);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut x] = *h;
    for i in 0..64 {
        let upper = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let choose = (e & f) ^ (!e & g);
        let t1 = x
            .wrapping_add(upper)
            .wrapping_add(choose)
            .wrapping_add(K[i])
            .wrapping_add(w[i]);
        let lower = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let majority = (a & b) ^ (a & c) ^ (b & c);
        let t2 = lower.wrapping_add(majority);
        x = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    for (old, value) in h.iter_mut().zip([a, b, c, d, e, f, g, x]) {
        *old = old.wrapping_add(value);
    }
}

pub fn digest(input: &[u8]) -> Option<[u8; 32]> {
    if input.len() > 65_536 {
        return None;
    }
    let bits = (input.len() as u64).checked_mul(8)?;
    let mut data = Vec::new();
    data.try_reserve_exact(input.len().checked_add(72)?).ok()?;
    data.extend_from_slice(input);
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bits.to_be_bytes());
    let mut h = INITIAL;
    for chunk in data.chunks_exact(64) {
        compress(&mut h, chunk);
    }
    let mut output = [0u8; 32];
    for (part, word) in output.chunks_exact_mut(4).zip(h) {
        part.copy_from_slice(&word.to_be_bytes());
    }
    Some(output)
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReadDigestError {
    Length,
    Truncated,
    Excess,
    Interrupted,
    Io(std::io::ErrorKind),
}

#[cfg(test)]
#[derive(Clone, Copy)]
pub(super) struct Stream {
    h: [u32; 8],
    block: [u8; 64],
    filled: usize,
}

#[cfg(test)]
impl Stream {
    /// One visit per schedule word, compression round and hash word.
    pub(super) const BLOCK_WORK: usize = 64 + 64 + 8;

    pub(super) fn new() -> Self {
        Self {
            h: INITIAL,
            block: [0; 64],
            filled: 0,
        }
    }

    pub(super) fn update(&mut self, bytes: &[u8]) {
        self.update_with_scratch(bytes, &mut [0; 64]);
    }

    pub(super) fn update_with_scratch(&mut self, mut bytes: &[u8], words: &mut [u32; 64]) {
        while !bytes.is_empty() {
            let take = (64 - self.filled).min(bytes.len());
            self.block[self.filled..self.filled + take].copy_from_slice(&bytes[..take]);
            self.filled += take;
            bytes = &bytes[take..];
            if self.filled == 64 {
                compress_with_scratch(&mut self.h, &self.block, words);
                self.filled = 0;
            }
        }
    }

    pub(super) fn finish(mut self, bits: u64) -> [u8; 32] {
        self.finish_with_scratch(bits, &mut [0; 64])
    }

    pub(super) fn finish_with_scratch(&mut self, bits: u64, words: &mut [u32; 64]) -> [u8; 32] {
        self.block[self.filled] = 0x80;
        self.filled += 1;
        if self.filled > 56 {
            self.block[self.filled..].fill(0);
            compress_with_scratch(&mut self.h, &self.block, words);
            self.block[..56].fill(0);
        } else {
            self.block[self.filled..56].fill(0);
        }
        self.block[56..].copy_from_slice(&bits.to_be_bytes());
        compress_with_scratch(&mut self.h, &self.block, words);
        let mut output = [0u8; 32];
        for (part, word) in output.chunks_exact_mut(4).zip(self.h) {
            part.copy_from_slice(&word.to_be_bytes());
        }
        output
    }
}

/// Hash exactly the caller-authenticated number of bytes, with bounded stack
/// storage and at most `expected_len + 17` read attempts. `max_len` is an
/// independently established input bound, not an observed replacement size.
/// The caller must separately authenticate file type, descriptor identity,
/// unchanged metadata, immutable custody, and the expected digest. This is
/// intended for coordinator evidence; generated native code never calls it.
#[cfg(test)]
pub(super) fn digest_reader_exact<R: std::io::Read + ?Sized>(
    reader: &mut R,
    expected_len: u64,
    max_len: u64,
) -> Result<[u8; 32], ReadDigestError> {
    if expected_len > max_len {
        return Err(ReadDigestError::Length);
    }
    let bits = expected_len.checked_mul(8).ok_or(ReadDigestError::Length)?;
    let mut stream = Stream::new();
    let mut buffer = [0u8; 8192];
    let mut remaining = expected_len;
    let mut interruptions = 0u8;
    loop {
        // Once the declared bytes have been consumed, read one byte solely
        // to distinguish exact EOF from an input that grew or was substituted.
        let requested = if remaining == 0 {
            1
        } else {
            remaining.min(buffer.len() as u64) as usize
        };
        match reader.read(&mut buffer[..requested]) {
            Ok(0) if remaining == 0 => return Ok(stream.finish(bits)),
            Ok(0) => return Err(ReadDigestError::Truncated),
            Ok(n) if n > requested => {
                return Err(ReadDigestError::Io(std::io::ErrorKind::InvalidData))
            }
            Ok(_) if remaining == 0 => return Err(ReadDigestError::Excess),
            Ok(n) => {
                stream.update(&buffer[..n]);
                remaining -= n as u64;
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                if interruptions == 16 {
                    return Err(ReadDigestError::Interrupted);
                }
                interruptions += 1;
            }
            Err(error) => return Err(ReadDigestError::Io(error.kind())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{digest, digest_reader_exact, ReadDigestError};

    #[test]
    fn hashes_across_padding_and_input_limit_boundaries() {
        // Independently calculated known answers for ASCII 'a'. In
        // particular, 55/56 cross the one-block padding boundary and 64/65
        // cross a message-block boundary.
        for (length, expected) in [
            (
                55,
                "9f4390f8d30c2dd92ec9f095b65e2b9ae9b0a925a5258e241c9f1e910f734318",
            ),
            (
                56,
                "b35439a4ac6f0948b6d6f9e3c6af0f5f590ce20f1bde7090ef7970686ec6738a",
            ),
            (
                64,
                "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb",
            ),
            (
                65,
                "635361c48bb9eab14198e76ea8ab7f1a41685d6ad62aa9146d301d4f17eb0ae0",
            ),
            (
                65_536,
                "bf718b6f653bebc184e1479f1935b8da974d701b893afcf49e701f3e2f9f9c5a",
            ),
        ] {
            let bytes = digest(&vec![b'a'; length]).expect("in-range digest");
            let actual: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            assert_eq!(actual, expected, "length {length}");
        }
        assert_eq!(digest(&vec![b'a'; 65_537]), None);
    }

    #[test]
    fn streaming_hash_handles_partial_reads_and_exact_boundaries() {
        struct OneByte(std::io::Cursor<Vec<u8>>);
        impl std::io::Read for OneByte {
            fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                let count = out.len().min(1);
                std::io::Read::read(&mut self.0, &mut out[..count])
            }
        }
        for length in [0usize, 55, 56, 64, 65, 1_000, 65_536] {
            let bytes = vec![b'a'; length];
            let expected = digest(&bytes).expect("in-range known-answer input");
            let mut input = OneByte(std::io::Cursor::new(bytes));
            assert_eq!(
                digest_reader_exact(&mut input, length as u64, length as u64),
                Ok(expected)
            );
        }
    }

    #[test]
    fn streaming_hash_matches_independent_large_known_answers() {
        // These exercise the reader's 8-KiB chunk boundary and a product
        // larger than the independently fixed 64-KiB serialized-plan limit.
        for (length, expected) in [
            (
                8_191,
                "d691798dcd3bab9099e84b4cbc484caef67262d1ef5dca83330d07f5ce4740dd",
            ),
            (
                8_192,
                "dd4e6730520932767ec0a9e33fe19c4ce24399d6eba4ff62f13013c9ed30ef87",
            ),
            (
                8_193,
                "9c10c48d1f1d6618db88fde2c25409181c9201ed34ec6815d62bcf57c10d177b",
            ),
            (
                65_537,
                "008ffc88d3c96a9f307524eb361e47c5222a887fc45fa0c1fb8d429c5c23b430",
            ),
        ] {
            let mut input = std::io::Cursor::new(vec![b'a'; length]);
            let bytes = digest_reader_exact(&mut input, length as u64, length as u64)
                .expect("exact bounded input");
            let actual: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            assert_eq!(actual, expected, "length {length}");
        }
    }

    #[test]
    fn streaming_hash_rejects_bad_length_and_io() {
        let mut short = std::io::Cursor::new(b"ab");
        assert_eq!(
            digest_reader_exact(&mut short, 3, 3),
            Err(ReadDigestError::Truncated)
        );
        let mut long = std::io::Cursor::new(b"ab");
        assert_eq!(
            digest_reader_exact(&mut long, 1, 1),
            Err(ReadDigestError::Excess)
        );
        let mut limited = std::io::Cursor::new(b"ab");
        assert_eq!(
            digest_reader_exact(&mut limited, 2, 1),
            Err(ReadDigestError::Length)
        );
        let mut overflow = std::io::empty();
        assert_eq!(
            digest_reader_exact(&mut overflow, u64::MAX, u64::MAX),
            Err(ReadDigestError::Length)
        );

        struct Interrupted {
            calls: u8,
        }
        impl std::io::Read for Interrupted {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                self.calls += 1;
                Err(std::io::ErrorKind::Interrupted.into())
            }
        }
        let mut input = Interrupted { calls: 0 };
        assert_eq!(
            digest_reader_exact(&mut input, 1, 1),
            Err(ReadDigestError::Interrupted)
        );
        assert_eq!(input.calls, 17);

        struct Denied;
        impl std::io::Read for Denied {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::PermissionDenied.into())
            }
        }
        assert_eq!(
            digest_reader_exact(&mut Denied, 1, 1),
            Err(ReadDigestError::Io(std::io::ErrorKind::PermissionDenied))
        );
    }
}
