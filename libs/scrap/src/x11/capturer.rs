use super::ffi::*;
use super::Display;
use hbb_common::libc;
use std::{io, ptr, slice};

// X writes directly into the slot other than the last delivered frame. The total
// pixel storage is unchanged: two shared slots instead of one plus a heap copy.
enum PreviousFrame {
    Shared(Option<usize>),
    // Some hosts have a low limit on the size of one SysV segment.
    Local(Vec<u8>),
}

pub struct Capturer {
    display: Display,
    shmid: i32,
    xcbid: u32,
    buffer: *const u8,
    size: usize,
    previous: PreviousFrame,
}

fn allocate(size: usize) -> io::Result<(i32, *const u8)> {
    unsafe {
        let shmid = libc::shmget(libc::IPC_PRIVATE, size, libc::IPC_CREAT | 0o600);
        if shmid == -1 {
            return Err(io::Error::last_os_error());
        }
        let buffer = libc::shmat(shmid, ptr::null(), libc::SHM_RDONLY);
        if buffer as isize == -1 {
            let err = io::Error::last_os_error();
            libc::shmctl(shmid, libc::IPC_RMID, ptr::null_mut());
            return Err(err);
        }
        Ok((shmid, buffer as *const u8))
    }
}

impl Capturer {
    pub fn new(display: Display) -> io::Result<Capturer> {
        // X pads each scanline to a four-byte boundary, including odd-width RGB565.
        let stride = (display.w() * display.pixfmt().bytes_per_pixel() + 3) & !3;
        let size = stride
            .checked_mul(display.h())
            .filter(|&n| n > 0 && n <= (u32::MAX as usize).min(isize::MAX as usize) / 2)
            .ok_or(io::ErrorKind::InvalidInput)?;
        let ((shmid, buffer), previous) = match allocate(2 * size) {
            Ok(segment) => (segment, PreviousFrame::Shared(None)),
            Err(_) => (allocate(size)?, PreviousFrame::Local(Vec::new())),
        };

        let server = display.server().raw();
        let xcbid = unsafe { xcb_generate_id(server) };
        unsafe {
            xcb_shm_attach(server, xcbid, shmid as u32, 0);
        }
        Ok(Capturer {
            display,
            shmid,
            xcbid,
            buffer,
            size,
            previous,
        })
    }

    pub fn display(&self) -> &Display {
        &self.display
    }

    fn get_image(&self, offset: u32) -> io::Result<()> {
        let rect = self.display.rect();
        unsafe {
            let request = xcb_shm_get_image(
                self.display.server().raw(),
                self.display.root(),
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                !0,
                XCB_IMAGE_FORMAT_Z_PIXMAP,
                self.xcbid,
                offset,
            );
            let response =
                xcb_shm_get_image_reply(self.display.server().raw(), request, ptr::null_mut());
            if response.is_null() {
                return Err(io::Error::new(io::ErrorKind::Other, "XShmGetImage failed"));
            }
            let bytes = (*response).size as usize;
            libc::free(response as *mut _);
            if bytes != self.size {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        Ok(())
    }

    pub fn frame(&mut self) -> io::Result<&[u8]> {
        let offset = match self.previous {
            PreviousFrame::Shared(Some(0)) => self.size,
            _ => 0,
        };
        self.get_image(offset as u32)?;
        // The reply completes the write. Offsets are 0 or size and the mutable
        // borrow prevents either slot from being reused while the caller reads it.
        let current = unsafe { slice::from_raw_parts(self.buffer.add(offset), self.size) };
        match &mut self.previous {
            PreviousFrame::Shared(last) => {
                if let Some(old) = *last {
                    let prior = unsafe { slice::from_raw_parts(self.buffer.add(old), self.size) };
                    if current == prior {
                        return Err(io::ErrorKind::WouldBlock.into());
                    }
                }
                *last = Some(offset);
            }
            PreviousFrame::Local(saved) => crate::would_block_if_equal(saved, current)?,
        }
        Ok(current)
    }
}

impl Drop for Capturer {
    fn drop(&mut self) {
        unsafe {
            // Detach segment from XCB.
            xcb_shm_detach(self.display.server().raw(), self.xcbid);
            // Detach segment from our space.
            libc::shmdt(self.buffer as *mut _);
            // Destroy the shared memory segment.
            libc::shmctl(self.shmid, libc::IPC_RMID, ptr::null_mut());
        }
    }
}
