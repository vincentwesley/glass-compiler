//! Glass OS's system calls (packages/kernel/os/kernel/syscall.h), as the C
//! user library makes them: the number in a7, arguments in a0 to a2, ecall.

use core::arch::asm;

pub const SYS_EXIT: u32 = 2;
pub const SYS_READ: u32 = 5;
pub const SYS_FSTAT: u32 = 8;
pub const SYS_SBRK: u32 = 12;
pub const SYS_OPEN: u32 = 15;
pub const SYS_WRITE: u32 = 16;
pub const SYS_CLOSE: u32 = 21;

#[inline]
pub fn call(num: u32, a0: u32, a1: u32, a2: u32) -> i32 {
    let r: i32;
    unsafe {
        asm!("ecall", inlateout("a0") a0 => r, in("a1") a1, in("a2") a2, in("a7") num, options(nostack));
    }
    r
}

pub fn write(fd: u32, bytes: &[u8]) {
    let mut at = 0;
    while at < bytes.len() {
        let n = call(
            SYS_WRITE,
            fd,
            bytes[at..].as_ptr() as u32,
            (bytes.len() - at) as u32,
        );
        if n <= 0 {
            return;
        }
        at += n as usize;
    }
}

pub fn exit(code: i32) -> ! {
    call(SYS_EXIT, code as u32, 0, 0);
    // exit does not come back; if it did, keep the hart idle.
    loop {
        core::hint::spin_loop();
    }
}

pub fn sbrk(n: u32) -> Option<*mut u8> {
    let r = call(SYS_SBRK, n, 0, 0);
    (r != -1).then_some(r as u32 as *mut u8)
}

/// The whole of a file, or None.
pub fn read_file(path: &[u8]) -> Option<alloc::vec::Vec<u8>> {
    let mut z = alloc::vec::Vec::from(path);
    z.push(0);
    let fd = call(SYS_OPEN, z.as_ptr() as u32, 0, 0);
    if fd < 0 {
        return None;
    }
    let mut st = [0u32; 4]; // type, ino, nlink, size
    if call(SYS_FSTAT, fd as u32, st.as_mut_ptr() as u32, 0) < 0 {
        return None;
    }
    let mut buf = alloc::vec![0u8; st[3] as usize];
    let mut at = 0;
    while at < buf.len() {
        let n = call(
            SYS_READ,
            fd as u32,
            buf[at..].as_mut_ptr() as u32,
            (buf.len() - at) as u32,
        );
        if n <= 0 {
            break;
        }
        at += n as usize;
    }
    call(SYS_CLOSE, fd as u32, 0, 0);
    buf.truncate(at);
    Some(buf)
}
