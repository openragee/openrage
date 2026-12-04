//! Little-endian byte slice helpers for GTA VI compiled script programs.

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
    pub(crate) fn write_u32(buf: &mut [u8], n: u32) {
        buf[..4].copy_from_slice(&n.to_le_bytes());
    }

    #[inline]
    pub(crate) fn write_i32(buf: &mut [u8], n: i32) {
        buf[..4].copy_from_slice(&n.to_le_bytes());
    }

    #[inline]
    pub(crate) fn write_u64(buf: &mut [u8], n: u64) {
        buf[..8].copy_from_slice(&n.to_le_bytes());
    }
}
