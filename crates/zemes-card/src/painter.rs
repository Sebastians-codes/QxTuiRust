//! Draws into what the terminal gives.

use std::os::fd::OwnedFd;
use std::sync::Arc;

use ash::vk;
use qxtui::terminal::pictures::{CardRing, Target};
use qxtui::{Rect, Size};

use crate::gpu::{Fault, Found, Gpu};
use crate::work::{ALL, Image, LAYER, Memory, Work, extent, turn};

const NEW: vk::ImageLayout = vk::ImageLayout::UNDEFINED;
const FILLED: vk::ImageLayout = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
const SAME: (u32, u32) = (vk::QUEUE_FAMILY_IGNORED, vk::QUEUE_FAMILY_IGNORED);

/// Draws the frames of one video, made with [`Format::Bgrx`](qxtui::terminal::pictures::Format)
/// or `Bgra`.
pub struct Painter {
    ring: Option<Ring>,
    readback: Option<Readback>,
    /// The other cards that showed buffers this one could draw into, `None` among them where a
    /// terminal didn't say which it has.
    pub(crate) good: Vec<Option<u64>>,
    /// Breaks a rule on purpose: frames are said to be done while the card is still at them.
    pub early: bool,
    gpu: Arc<Gpu>,
}

/// The terminal's buffers, taken in.
struct Ring {
    id: u32,
    /// The work goes first, for it waits until the card is done with the picture.
    each: Vec<(Work, Image)>,
}

/// A frame on its way into memory.
struct Readback {
    work: Work,
    image: Image,
    memory: Memory,
    size: Size,
}

impl Painter {
    pub fn new(gpu: &Arc<Gpu>) -> Self {
        Self { ring: None, readback: None, good: Vec::new(), early: false, gpu: gpu.clone() }
    }

    /// Has the card draw a frame and shows it: in the terminal's own buffer, or by way of
    /// memory. `draw` records what fills the picture it is given, which is in the layout
    /// `TRANSFER_DST_OPTIMAL` and has to be left in it. The card may still be at it when this
    /// returns: what `draw` reads from has to outlive the painter, whose drop waits for the card.
    ///
    /// Answers the frame's number, or `None` where the terminal's buffers were none for this
    /// card: the next frame goes through memory then.
    pub fn show(
        &mut self,
        target: Target<'_>,
        changed: &[Rect],
        draw: impl FnOnce(&ash::Device, vk::CommandBuffer, vk::Image),
    ) -> Result<Option<u64>, Fault> {
        match target {
            Target::Card(frame) => {
                if self.take(frame.ring(), frame.buffer()).is_err() {
                    frame.unusable();
                    return Ok(None);
                }
                Ok(Some(match self.draw(frame.buffer(), draw)? {
                    Some(done) if !self.early => frame.show_when(done, changed),
                    _ => frame.show(changed),
                }))
            }
            Target::Memory(mut frame) => {
                let size = frame.size();
                let pixels = self.read_back(size, draw)?;
                let rows = pixels.chunks_exact(size.w as usize * 4);
                frame.rows().zip(rows).for_each(|(row, from)| row.copy_from_slice(from));
                Ok(Some(frame.show(changed)))
            }
        }
    }

    /// Takes in the buffers of a ring this doesn't have yet. `buffer` is one to try.
    pub(crate) fn take(&mut self, ring: &CardRing, buffer: usize) -> Result<(), Fault> {
        if self.ring.as_ref().is_some_and(|had| had.id == ring.id) {
            return Ok(());
        }
        // A driver knows the buffers of its own card. The device to try others on isn't made for
        // nothing: NVIDIA's holds up the whole program for up to 0.3 s meanwhile.
        let own = ring.window == Some(self.gpu.found.node);
        if !own && !self.good.contains(&ring.window) {
            attempt(&self.gpu.found, ring, buffer)?;
            self.good.push(ring.window);
        }
        self.ring = Some(Ring::take(&self.gpu, ring)?);
        Ok(())
    }

    /// Draws into one of the buffers taken in. What is answered can be read when that is done.
    pub(crate) fn draw(
        &self,
        buffer: usize,
        draw: impl FnOnce(&ash::Device, vk::CommandBuffer, vk::Image),
    ) -> Result<Option<OwnedFd>, Fault> {
        let ring = self.ring.as_ref().expect("a ring was taken in");
        let (work, image) = &ring.each[buffer];
        let to_the_window = (self.gpu.family, vk::QUEUE_FAMILY_FOREIGN_EXT);
        work.start_and_say(|device, commands| {
            // what is in there is not wanted, so it needn't be asked back
            turn(device, commands, image.handle, (NEW, FILLED), SAME);
            draw(device, commands, image.handle);
            let general = vk::ImageLayout::GENERAL;
            turn(device, commands, image.handle, (FILLED, general), to_the_window);
        })
    }

    /// Draws into a picture of its own and answers its pixels.
    pub(crate) fn read_back(
        &mut self,
        size: Size,
        draw: impl FnOnce(&ash::Device, vk::CommandBuffer, vk::Image),
    ) -> Result<&[u8], Fault> {
        if self.readback.as_ref().is_none_or(|was| was.size != size) {
            self.readback = Some(Readback::new(&self.gpu, size)?);
        }
        let to = self.readback.as_mut().expect("just made");
        let source = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
        to.work.start(|device, commands| {
            turn(device, commands, to.image.handle, (NEW, FILLED), SAME);
            draw(device, commands, to.image.handle);
            turn(device, commands, to.image.handle, (FILLED, source), SAME);
            copy_out(device, commands, (to.image.handle, source), &to.memory, size);
        })?;
        to.work.wait()?;
        Ok(to.memory.bytes())
    }
}

/// Copies the pixels of a picture to where the processor reads them.
pub(crate) fn copy_out(
    device: &ash::Device,
    commands: vk::CommandBuffer,
    (from, layout): (vk::Image, vk::ImageLayout),
    to: &Memory,
    size: Size,
) {
    let all = vk::BufferImageCopy::default().image_subresource(LAYER).image_extent(extent(size));
    let done = vk::MemoryBarrier::default()
        .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
        .dst_access_mask(vk::AccessFlags::HOST_READ);
    let (copy, host) = (vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::HOST);
    let none = vk::DependencyFlags::empty();
    // SAFETY: the commands are being recorded, and the memory has room for the picture.
    unsafe {
        device.cmd_copy_image_to_buffer(commands, from, layout, to.handle, &[all]);
        device.cmd_pipeline_barrier(commands, copy, host, none, &[done], &[], &[]);
    }
}

impl Ring {
    fn take(gpu: &Arc<Gpu>, ring: &CardRing) -> Result<Self, Fault> {
        let one = |fd| Ok((Work::new(gpu)?, Image::of(gpu, ring, fd)?));
        let each = ring.buffers.iter().map(one).collect::<Result<_, Fault>>()?;
        Ok(Self { id: ring.id, each })
    }
}

impl Readback {
    fn new(gpu: &Arc<Gpu>, size: Size) -> Result<Self, Fault> {
        Ok(Self {
            work: Work::new(gpu)?,
            image: Image::new(gpu, size)?,
            memory: Memory::new(gpu, size.w as usize * size.h as usize * 4)?,
            size,
        })
    }
}

/// Draws into another card's buffer on a device made for this alone: a driver that accepts what
/// it can't use may lose the device it is used on.
fn attempt(card: &Found, ring: &CardRing, buffer: usize) -> Result<(), Fault> {
    let gpu = Arc::new(card.open()?);
    let ring = Ring::take(&gpu, ring)?;
    let (work, image) = &ring.each[buffer];
    work.start(|device, commands| {
        turn(device, commands, image.handle, (NEW, FILLED), SAME);
        let black = vk::ClearColorValue::default();
        // SAFETY: the commands are being recorded, and the picture was just made ready for it.
        unsafe { device.cmd_clear_color_image(commands, image.handle, FILLED, &black, &[ALL]) };
    })?;
    work.wait()
}
