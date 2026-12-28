//! A picture that wanders to the left and comes in again on the right.

use std::sync::Arc;

use ash::vk;
use qxtui::Size;

use crate::gpu::{Fault, Gpu};
use crate::work::{Image, LAYER, Memory, Work, extent, turn};

const FILLED: vk::ImageLayout = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
const SOURCE: vk::ImageLayout = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;

/// How far it goes each frame.
const STEP: u64 = 4;

pub struct Scene {
    pub size: Size,
    still: Image,
}

impl Scene {
    pub fn new(gpu: &Arc<Gpu>, size: Size) -> Result<Self, Fault> {
        let still = Image::new(gpu, size)?;
        let mut pixels = Memory::new(gpu, size.w as usize * size.h as usize * 4)?;
        for (y, row) in (0..size.h).zip(pixels.bytes().chunks_exact_mut(size.w as usize * 4)) {
            for (x, pixel) in (0..size.w).zip(row.as_chunks_mut::<4>().0) {
                *pixel = colour(size, x, y);
            }
        }
        let same = (vk::QUEUE_FAMILY_IGNORED, vk::QUEUE_FAMILY_IGNORED);
        let work = Work::new(gpu)?;
        work.start(|device, commands| {
            turn(device, commands, still.handle, (vk::ImageLayout::UNDEFINED, FILLED), same);
            let all =
                vk::BufferImageCopy::default().image_subresource(LAYER).image_extent(extent(size));
            // SAFETY: the commands are being recorded, and both are of the same size.
            unsafe {
                let (from, to) = (pixels.handle, still.handle);
                device.cmd_copy_buffer_to_image(commands, from, to, FILLED, &[all]);
            }
            turn(device, commands, still.handle, (FILLED, SOURCE), same);
        })?;
        work.wait()?;
        Ok(Self { size, still })
    }

    /// Records frame `n`, which fills a picture of the scene's size.
    pub fn draw(&self, n: u64, device: &ash::Device, commands: vk::CommandBuffer, into: vk::Image) {
        let Size { w, h } = self.size;
        let gone = (n * STEP % w as u64) as i32;
        let part = |from: i32, to: i32, wide: i32| vk::ImageCopy {
            src_subresource: LAYER,
            src_offset: vk::Offset3D { x: from, y: 0, z: 0 },
            dst_subresource: LAYER,
            dst_offset: vk::Offset3D { x: to, y: 0, z: 0 },
            extent: extent(Size::new(wide, h)),
        };
        let parts = [part(gone, 0, w - gone), part(0, w - gone, gone)];
        let parts = if gone == 0 { &parts[..1] } else { &parts };
        // SAFETY: the commands are being recorded, and both pictures are of the same size.
        unsafe {
            device.cmd_copy_image(commands, self.still.handle, SOURCE, into, FILLED, parts);
        }
    }

    /// What frame `n` has at a place, blue first.
    pub fn pixel(size: Size, n: u64, x: i32, y: i32) -> [u8; 4] {
        colour(size, ((x as u64 + n * STEP) % size.w as u64) as i32, y)
    }
}

fn colour(size: Size, x: i32, y: i32) -> [u8; 4] {
    let part = |v: i32, of: i32| (i64::from(v) * 255 / i64::from(of.max(1))) as u8;
    let square = (x / 32 + y / 32) % 2 == 0;
    [part(x, size.w), part(y, size.h), if square { 200 } else { 60 }, 255]
}
