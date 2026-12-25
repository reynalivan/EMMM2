use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

/// Pure-Rust RFC 1321 MD5 implementation (avoids adding an external `md5` crate dependency).
pub struct Md5Hasher {
    state: [u32; 4],
    count: u64,
    buffer: [u8; 64],
}

impl Default for Md5Hasher {
    fn default() -> Self {
        Self::new()
    }
}

impl Md5Hasher {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];

    pub fn new() -> Self {
        Self {
            state: [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476],
            count: 0,
            buffer: [0; 64],
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut m = [0_u32; 16];
        for (i, word) in m.iter_mut().enumerate() {
            let off = i * 4;
            *word =
                u32::from_le_bytes([block[off], block[off + 1], block[off + 2], block[off + 3]]);
        }
        let [mut a, mut b, mut c, mut d] = self.state;
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let temp = d;
            d = c;
            c = b;
            let sum = a
                .wrapping_add(f)
                .wrapping_add(Self::K[i])
                .wrapping_add(m[g]);
            b = b.wrapping_add(sum.rotate_left(Self::S[i]));
            a = temp;
        }
        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
    }

    pub fn update(&mut self, mut input: &[u8]) {
        let mut idx = (self.count as usize) & 63;
        self.count = self.count.wrapping_add(input.len() as u64);
        if idx > 0 {
            let need = 64 - idx;
            if input.len() >= need {
                self.buffer[idx..64].copy_from_slice(&input[..need]);
                let block = self.buffer;
                self.compress(&block);
                input = &input[need..];
                idx = 0;
            } else {
                self.buffer[idx..idx + input.len()].copy_from_slice(input);
                return;
            }
        }
        while input.len() >= 64 {
            let block: [u8; 64] = input[..64].try_into().expect("64-byte slice");
            self.compress(&block);
            input = &input[64..];
        }
        if !input.is_empty() {
            self.buffer[idx..idx + input.len()].copy_from_slice(input);
        }
    }

    pub fn finalize_hex(mut self) -> String {
        let bit_len = self.count.wrapping_mul(8);
        let idx = (self.count as usize) & 63;
        let pad_len = if idx < 56 { 56 - idx } else { 120 - idx };
        let mut pad = [0_u8; 64];
        pad[0] = 0x80;
        let mut remaining = pad_len;
        let mut first = true;
        while remaining > 0 {
            let chunk = remaining.min(64);
            let slice = if first {
                &pad[..chunk]
            } else {
                &[0_u8; 64][..chunk]
            };
            self.update(slice);
            remaining -= chunk;
            first = false;
        }
        self.update(&bit_len.to_le_bytes());
        let mut out = String::with_capacity(32);
        for word in self.state {
            for byte in word.to_le_bytes() {
                out.push_str(&format!("{byte:02x}"));
            }
        }
        out
    }
}

/// Computes the lowercase 32-character hex MD5 digest of a file using buffered reads.
pub fn md5_file_hex(path: &Path) -> std::io::Result<String> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut hasher = Md5Hasher::new();
    let mut buf = [0_u8; 64 * 1024];
    loop {
        let read = reader.read(&mut buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hasher.finalize_hex())
}

#[cfg(test)]
mod tests {
    use super::{md5_file_hex, Md5Hasher};

    fn md5_str(input: &str) -> String {
        let mut h = Md5Hasher::new();
        h.update(input.as_bytes());
        h.finalize_hex()
    }

    #[test]
    fn matches_rfc1321_test_vectors() {
        assert_eq!(md5_str(""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_str("abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            md5_str("message digest"),
            "f96b697d7cb7938d525a2f31aaf161d0"
        );
        assert_eq!(
            md5_str("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789"),
            "d174ab98d277d9f5a5611c2c9f419d9f"
        );
    }

    #[test]
    fn hashes_file_contents() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("sample.bin");
        std::fs::write(&file, b"abc").expect("write fixture");
        assert_eq!(
            md5_file_hex(&file).expect("hash file"),
            "900150983cd24fb0d6963f7d28e17f72"
        );
    }
}
