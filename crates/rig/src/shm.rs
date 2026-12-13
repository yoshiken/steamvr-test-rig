//! The shared memory, created by the rig and opened by the driver.

use std::io;
use std::ptr::{addr_of, addr_of_mut};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_ALL_ACCESS,
    MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
};

use crate::image::{Frame, Order};
use crate::{
    capture_status, controllers, Capture, Hand, Haptic, Head, Shared, Tracker, MAGIC, MAP_SIZE,
    NAME, PIXELS_OFFSET, TRACKERS,
};

/// The virtual headset and hands, while this value lives (the driver keeps the last state
/// after).
pub struct Devices {
    map: HANDLE,
    view: *mut Shared,
}

// SAFETY: the view is process memory; writes are single values read by another process.
unsafe impl Send for Devices {}

impl Devices {
    /// Creates (or joins) the shared memory and marks it ready: the headset worn at its
    /// default pose, both hands out of range.
    pub fn open() -> io::Result<Self> {
        let name: Vec<u16> = NAME.encode_utf16().chain(Some(0)).collect();
        let size = MAP_SIZE as u32;
        // SAFETY: plain Win32 calls; the view is checked before use and unmapped on drop.
        unsafe {
            let map = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                size,
                PCWSTR(name.as_ptr()),
            )?;
            let view = MapViewOfFile(map, FILE_MAP_ALL_ACCESS, 0, 0, size as usize)
                .Value
                .cast::<Shared>();
            if view.is_null() {
                let e = io::Error::last_os_error();
                let _ = CloseHandle(map);
                return Err(e);
            }
            let devices = Self { map, view };
            devices.set_head(Head::default());
            devices.set_hand(0, Hand::default());
            devices.set_hand(1, Hand::default());
            addr_of_mut!((*view).capture).write_volatile(Capture::default());
            addr_of_mut!((*view).controllers).write_volatile(controllers::INDEX);
            addr_of_mut!((*view).trackers).write_volatile([Tracker::default(); TRACKERS]);
            addr_of_mut!((*view).haptics).write_volatile([Haptic::default(); 2]);
            addr_of_mut!((*view).magic).write_volatile(MAGIC);
            Ok(devices)
        }
    }

    /// Sets the headset for the driver's next frame.
    pub fn set_head(&self, head: Head) {
        // SAFETY: the view is mapped while `self` lives.
        unsafe { addr_of_mut!((*self.view).head).write_volatile(head) }
    }

    /// The headset as last set.
    pub fn head(&self) -> Head {
        // SAFETY: as above.
        unsafe { addr_of!((*self.view).head).read_volatile() }
    }

    /// Sets hand `i` (0 = left, 1 = right) for the driver's next frame, with the skeleton
    /// its finger curls make.
    pub fn set_hand(&self, i: usize, hand: Hand) {
        assert!(i < 2, "hand {i}");
        let bones = crate::skeleton::hand(i == 0, hand.fingers);
        // SAFETY: as above.
        unsafe {
            addr_of_mut!((*self.view).bones[i]).write_volatile(bones);
            addr_of_mut!((*self.view).hands[i]).write_volatile(hand);
        }
    }

    /// Hand `i` as last set.
    pub fn hand(&self, i: usize) -> Hand {
        assert!(i < 2, "hand {i}");
        // SAFETY: as above.
        unsafe { addr_of!((*self.view).hands[i]).read_volatile() }
    }

    /// Which controllers the hands are (see [`controllers`]).
    pub fn set_controllers(&self, kind: u32) {
        // SAFETY: as above.
        unsafe { addr_of_mut!((*self.view).controllers).write_volatile(kind) }
    }

    /// Sets tracker `i` for the driver's next frame.
    pub fn set_tracker(&self, i: usize, tracker: Tracker) {
        assert!(i < TRACKERS, "tracker {i}");
        // SAFETY: as above.
        unsafe { addr_of_mut!((*self.view).trackers[i]).write_volatile(tracker) }
    }

    /// Tracker `i` as last set.
    pub fn tracker(&self, i: usize) -> Tracker {
        assert!(i < TRACKERS, "tracker {i}");
        // SAFETY: as above.
        unsafe { addr_of!((*self.view).trackers[i]).read_volatile() }
    }

    /// Vibration asked of the left and right hand so far.
    pub fn haptics(&self) -> [Haptic; 2] {
        // SAFETY: as above; the driver writes each field whole.
        unsafe { addr_of!((*self.view).haptics).read_volatile() }
    }

    /// Frames the driver has run since it found this memory.
    pub fn driver_frames(&self) -> u32 {
        // SAFETY: as above.
        unsafe { addr_of!((*self.view).driver_frames).read_volatile() }
    }

    /// Waits until the driver has run `frames` more frames (it has seen what was set).
    pub fn settle(&self, frames: u32, timeout: Duration) -> bool {
        let start = self.driver_frames();
        let until = Instant::now() + timeout;
        while Instant::now() < until {
            if self.driver_frames().wrapping_sub(start) >= frames {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }
}

impl Devices {
    /// What the headset shows to `eye` (0 left, 1 right) on the driver's next frame: the
    /// layers the compositor hands it, blended.
    pub fn capture(&self, eye: u32, timeout: Duration) -> Result<Frame, String> {
        // SAFETY: the view is mapped while `self` lives; the driver writes the picture before
        // it sets `done`, and nothing else writes it until the next request.
        unsafe {
            let c = addr_of_mut!((*self.view).capture);
            let request = addr_of!((*c).done).read_volatile().wrapping_add(1);
            addr_of_mut!((*c).eye).write_volatile(eye);
            std::sync::atomic::fence(std::sync::atomic::Ordering::Release);
            addr_of_mut!((*c).request).write_volatile(request);
            let until = Instant::now() + timeout;
            while addr_of!((*c).done).read_volatile() != request {
                if Instant::now() > until {
                    return Err("the headset showed no frame (is the compositor running?)".into());
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            std::sync::atomic::fence(std::sync::atomic::Ordering::Acquire);
            let got = c.read_volatile();
            match got.status {
                capture_status::OK => {}
                capture_status::NO_LAYERS => {
                    return Err("the compositor handed the headset nothing to show".into())
                }
                capture_status::FORMAT => {
                    return Err(format!(
                        "a layer has DXGI format {}, which the driver cannot read",
                        got.detail
                    ))
                }
                capture_status::TOO_LARGE => {
                    return Err(format!(
                        "the picture is {} pixels wide, too large",
                        got.detail
                    ))
                }
                other => {
                    return Err(format!(
                        "the driver could not read the layers (status {other}, {})",
                        got.detail
                    ))
                }
            }
            let (w, h) = (got.width, got.height);
            let pixels = std::slice::from_raw_parts(
                self.view.cast::<u8>().add(PIXELS_OFFSET),
                w as usize * h as usize * 4,
            );
            Ok(Frame::from_rows(w, h, w as usize * 4, Order::Rgba, pixels))
        }
    }
}

impl Drop for Devices {
    fn drop(&mut self) {
        // SAFETY: mapped and opened in `open`.
        unsafe {
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.view.cast(),
            });
            let _ = CloseHandle(self.map);
        }
    }
}
