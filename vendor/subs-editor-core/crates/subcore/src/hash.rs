//! OpenSubtitles 64-bit video file hasher (`MovieHasher`) and 32-bit `MurmurHash3`
//! (inspired by `SubtitleEdit/src/libse/Common/MovieHasher.cs` and `MurMurHash3.cs`).
//!
//! Zero external dependencies, streaming I/O (only reads 128 KiB regardless of video file size).

use crate::error::{Result, SubError};
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;

/// OpenSubtitles hash chunk size (64 KiB at start + 64 KiB at end).
pub const OPENSUBTITLES_CHUNK_SIZE: usize = 65_536;

/// Computes the standard 16-character lowercase hex OpenSubtitles hash for a video file on disk.
///
/// Only reads the first 64 KiB and last 64 KiB of the file — constant memory even for 50 GB movies.
pub fn movie_hash_file(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    movie_hash_reader(&mut file)
}

/// Computes the standard 16-character lowercase hex OpenSubtitles hash from an in-memory buffer.
pub fn movie_hash_bytes(bytes: &[u8]) -> Result<String> {
    let mut cursor = Cursor::new(bytes);
    movie_hash_reader(&mut cursor)
}

/// Computes the OpenSubtitles 64-bit hash from any seekable reader.
///
/// Algorithm (OpenSubtitles / MPC-HC / Subtitle Edit `MovieHasher`):
/// `hash = file_size + sum(first 64 KiB as LE u64) + sum(last 64 KiB as LE u64)` (wrapping `u64`).
pub fn movie_hash_reader<R: Read + Seek>(reader: &mut R) -> Result<String> {
    let file_size = reader.seek(SeekFrom::End(0))?;
    if file_size < OPENSUBTITLES_CHUNK_SIZE as u64 {
        return Err(SubError::InvalidArgument(format!(
            "media too small for OpenSubtitles hash ({file_size} bytes < {OPENSUBTITLES_CHUNK_SIZE})"
        )));
    }

    let mut hash: u64 = file_size;
    let mut buf = vec![0u8; OPENSUBTITLES_CHUNK_SIZE];

    // First 64 KiB
    reader.seek(SeekFrom::Start(0))?;
    reader.read_exact(&mut buf)?;
    for chunk in buf.as_chunks::<8>().0 {
        hash = hash.wrapping_add(u64::from_le_bytes(*chunk));
    }

    // Last 64 KiB
    reader.seek(SeekFrom::Start(file_size - OPENSUBTITLES_CHUNK_SIZE as u64))?;
    reader.read_exact(&mut buf)?;
    for chunk in buf.as_chunks::<8>().0 {
        hash = hash.wrapping_add(u64::from_le_bytes(*chunk));
    }

    Ok(format!("{hash:016x}"))
}

/// Standard 32-bit MurmurHash3 (`x86_32`) for fast cue/text/bitmap fingerprinting.
pub fn murmurhash3_32(data: &[u8], seed: u32) -> u32 {
    const C1: u32 = 0xCC9E_2D51;
    const C2: u32 = 0x1B87_3593;

    let mut h1 = seed;
    let (chunks, tail) = data.as_chunks::<4>();

    for chunk in chunks {
        let mut k1 = u32::from_le_bytes(*chunk);
        k1 = k1.wrapping_mul(C1);
        k1 = k1.rotate_left(15);
        k1 = k1.wrapping_mul(C2);

        h1 ^= k1;
        h1 = h1.rotate_left(13);
        h1 = h1.wrapping_mul(5).wrapping_add(0xE654_6B64);
    }

    let mut k1 = 0u32;
    if tail.len() >= 3 {
        k1 ^= (tail[2] as u32) << 16;
    }
    if tail.len() >= 2 {
        k1 ^= (tail[1] as u32) << 8;
    }
    if !tail.is_empty() {
        k1 ^= tail[0] as u32;
        k1 = k1.wrapping_mul(C1);
        k1 = k1.rotate_left(15);
        k1 = k1.wrapping_mul(C2);
        h1 ^= k1;
    }

    h1 ^= data.len() as u32;
    h1 ^= h1 >> 16;
    h1 = h1.wrapping_mul(0x85EB_CA6B);
    h1 ^= h1 >> 13;
    h1 = h1.wrapping_mul(0xC2B2_AE35);
    h1 ^= h1 >> 16;
    h1
}
