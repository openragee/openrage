//! Little- and big-endian slice and reader helpers built on `std` byte conversions.
// Individual helpers are called from feature-gated modules (`meta`, `gta6`, `awc`, `fxc`), so a
// subset of features leaves the rest unused.
#![allow(dead_code)]

use std::io;

/// Little-endian reads and writes over byte slices.
pub(crate) mod le {
    #[inline]
    pub(crate) fn read_u16(buf: &[u8]) -> u16 {
        u16::from_le_bytes(buf[..2].try_into().unwrap())
    }

    #[inline]
    pub(crate) fn read_u32(buf: &[u8]) -> u32 {
        u32::from_le_bytes(buf[..4].try_into().unwrap())
    }

    #[inline]
    pub(crate) fn read_i32(buf: &[u8]) -> i32 {
        i32::from_le_bytes(buf[..4].try_into().unwrap())
    }

    #[inline]
    pub(crate) fn read_u64(buf: &[u8]) -> u64 {
        u64::from_le_bytes(buf[..8].try_into().unwrap())
    }

    #[inline]
    pub(crate) fn read_u32_into(src: &[u8], dst: &mut [u32]) {
        assert_eq!(src.len(), dst.len() * 4);
        for (chunk, out) in src.as_chunks::<4>().0.iter().zip(dst.iter_mut()) {
            *out = u32::from_le_bytes(*chunk);
        }
    }

    #[inline]
    pub(crate) fn read_u64_into(src: &[u8], dst: &mut [u64]) {
        assert_eq!(src.len(), dst.len() * 8);
        for (chunk, out) in src.as_chunks::<8>().0.iter().zip(dst.iter_mut()) {
            *out = u64::from_le_bytes(*chunk);
        }
    }

    #[inline]
    pub(crate) fn write_u16(buf: &mut [u8], n: u16) {
        buf[..2].copy_from_slice(&n.to_le_bytes());
    }

    #[inline]
    pub(crate) fn write_u32(buf: &mut [u8], n: u32) {
        buf[..4].copy_from_slice(&n.to_le_bytes());
    }

    #[inline]
    pub(crate) fn write_i32(buf: &mut [u8], n: i32) {
        buf[..4].copy_from_slice(&n.to_le_bytes());
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn write_f32(buf: &mut [u8], n: f32) {
        buf[..4].copy_from_slice(&n.to_le_bytes());
    }

    #[inline]
    pub(crate) fn write_u64(buf: &mut [u8], n: u64) {
        buf[..8].copy_from_slice(&n.to_le_bytes());
    }

    #[inline]
    pub(crate) fn write_u32_into(src: &[u32], dst: &mut [u8]) {
        assert_eq!(dst.len(), src.len() * 4);
        for (&val, chunk) in src.iter().zip(dst.as_chunks_mut::<4>().0.iter_mut()) {
            *chunk = val.to_le_bytes();
        }
    }

    #[inline]
    pub(crate) fn write_u64_into(src: &[u64], dst: &mut [u8]) {
        assert_eq!(dst.len(), src.len() * 8);
        for (&val, chunk) in src.iter().zip(dst.as_chunks_mut::<8>().0.iter_mut()) {
            *chunk = val.to_le_bytes();
        }
    }
}

/// Big-endian reads and writes over byte slices.
pub(crate) mod be {
    #[inline]
    pub(crate) fn read_u32(buf: &[u8]) -> u32 {
        u32::from_be_bytes(buf[..4].try_into().unwrap())
    }

    #[inline]
    pub(crate) fn read_u32_into(src: &[u8], dst: &mut [u32]) {
        assert_eq!(src.len(), dst.len() * 4);
        for (chunk, out) in src.as_chunks::<4>().0.iter().zip(dst.iter_mut()) {
            *out = u32::from_be_bytes(*chunk);
        }
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn write_u32(buf: &mut [u8], n: u32) {
        buf[..4].copy_from_slice(&n.to_be_bytes());
    }

    #[inline]
    pub(crate) fn write_u32_into(src: &[u32], dst: &mut [u8]) {
        assert_eq!(dst.len(), src.len() * 4);
        for (&val, chunk) in src.iter().zip(dst.as_chunks_mut::<4>().0.iter_mut()) {
            *chunk = val.to_be_bytes();
        }
    }
}

/// Endian-aware primitive reads from any [`io::Read`].
pub(crate) trait ReadBytesExt: io::Read {
    #[inline]
    fn read_u8(&mut self) -> io::Result<u8> {
        let mut buf = [0u8; 1];
        self.read_exact(&mut buf)?;
        Ok(buf[0])
    }

    #[inline]
    fn read_u16_le(&mut self) -> io::Result<u16> {
        let mut buf = [0u8; 2];
        self.read_exact(&mut buf)?;
        Ok(u16::from_le_bytes(buf))
    }

    #[inline]
    fn read_i16_le(&mut self) -> io::Result<i16> {
        let mut buf = [0u8; 2];
        self.read_exact(&mut buf)?;
        Ok(i16::from_le_bytes(buf))
    }

    #[inline]
    fn read_u32_le(&mut self) -> io::Result<u32> {
        let mut buf = [0u8; 4];
        self.read_exact(&mut buf)?;
        Ok(u32::from_le_bytes(buf))
    }

    #[inline]
    fn read_i32_le(&mut self) -> io::Result<i32> {
        let mut buf = [0u8; 4];
        self.read_exact(&mut buf)?;
        Ok(i32::from_le_bytes(buf))
    }

    #[inline]
    fn read_u48_le(&mut self) -> io::Result<u64> {
        let mut buf = [0u8; 8];
        self.read_exact(&mut buf[..6])?;
        Ok(u64::from_le_bytes(buf))
    }

    #[inline]
    fn read_u64_le(&mut self) -> io::Result<u64> {
        let mut buf = [0u8; 8];
        self.read_exact(&mut buf)?;
        Ok(u64::from_le_bytes(buf))
    }

    #[inline]
    fn read_i64_le(&mut self) -> io::Result<i64> {
        let mut buf = [0u8; 8];
        self.read_exact(&mut buf)?;
        Ok(i64::from_le_bytes(buf))
    }

    #[inline]
    fn read_f32_le(&mut self) -> io::Result<f32> {
        let mut buf = [0u8; 4];
        self.read_exact(&mut buf)?;
        Ok(f32::from_le_bytes(buf))
    }

    #[inline]
    fn read_f64_le(&mut self) -> io::Result<f64> {
        let mut buf = [0u8; 8];
        self.read_exact(&mut buf)?;
        Ok(f64::from_le_bytes(buf))
    }

    #[inline]
    fn read_u16_be(&mut self) -> io::Result<u16> {
        let mut buf = [0u8; 2];
        self.read_exact(&mut buf)?;
        Ok(u16::from_be_bytes(buf))
    }

    #[inline]
    fn read_i16_be(&mut self) -> io::Result<i16> {
        let mut buf = [0u8; 2];
        self.read_exact(&mut buf)?;
        Ok(i16::from_be_bytes(buf))
    }

    #[inline]
    fn read_u32_be(&mut self) -> io::Result<u32> {
        let mut buf = [0u8; 4];
        self.read_exact(&mut buf)?;
        Ok(u32::from_be_bytes(buf))
    }

    #[inline]
    fn read_i32_be(&mut self) -> io::Result<i32> {
        let mut buf = [0u8; 4];
        self.read_exact(&mut buf)?;
        Ok(i32::from_be_bytes(buf))
    }

    #[inline]
    fn read_u64_be(&mut self) -> io::Result<u64> {
        let mut buf = [0u8; 8];
        self.read_exact(&mut buf)?;
        Ok(u64::from_be_bytes(buf))
    }

    #[inline]
    fn read_i64_be(&mut self) -> io::Result<i64> {
        let mut buf = [0u8; 8];
        self.read_exact(&mut buf)?;
        Ok(i64::from_be_bytes(buf))
    }

    #[inline]
    fn read_f32_be(&mut self) -> io::Result<f32> {
        let mut buf = [0u8; 4];
        self.read_exact(&mut buf)?;
        Ok(f32::from_be_bytes(buf))
    }
}

impl<R: io::Read + ?Sized> ReadBytesExt for R {}
