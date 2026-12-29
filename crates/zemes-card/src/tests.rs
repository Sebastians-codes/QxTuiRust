//! A second device plays the terminal's window: it makes the buffers, as the protocol has it,
//! and reads back what was drawn. Without a card there is nothing to try, and the tests say so.

use std::os::fd::{FromRawFd, OwnedFd};
use std::sync::Arc;

use ash::{ext, vk};
use qxtui::Size;
use qxtui::terminal::pictures::{CardRing, Format};
use rustix::event::{PollFd, PollFlags, poll};
use rustix::time::Timespec;

use crate::gpu::{DMA_BUF, Fault, Found, Gpu, Tried, cards};
use crate::painter::{Painter, copy_out};
use crate::scene::Scene;
use crate::work::{Image, Memory, Work, turn};

/// `DRM_FORMAT_MOD_LINEAR`: plain rows.
const PLAIN: u64 = 0;

struct Window {
    gpu: Arc<Gpu>,
    images: Vec<Image>,
    work: Work,
}

impl Window {
    /// A window with two buffers for a program that draws with `card`.
    fn new(gpu: &Arc<Gpu>, card: &Found, size: Size, id: u32) -> Result<(Self, CardRing), Fault> {
        let ours = gpu.found.card();
        let theirs = card.card();
        let same = ours.device == theirs.device;
        let layouts: Vec<u64> =
            theirs.modifiers.into_iter().filter(|m| ours.modifiers.contains(m)).collect();
        let layouts = if same { layouts } else { vec![PLAIN] };
        let mut ring = CardRing {
            id,
            buffers: Vec::new(),
            size,
            format: Format::Bgrx,
            stride: 0,
            offset: 0,
            modifier: PLAIN,
            window: Some(ours.device),
        };
        let mut images = Vec::new();
        for _ in 0..2 {
            let image = make(gpu, &layouts, &mut ring)?;
            images.push(image);
        }
        Ok((Self { gpu: gpu.clone(), images, work: Work::new(gpu)? }, ring))
    }

    /// What is in a buffer once the program's card has let go of it.
    fn pixels(&self, buffer: usize, size: Size) -> Vec<u8> {
        let mut memory = Memory::new(&self.gpu, size.w as usize * size.h as usize * 4).unwrap();
        let image = self.images[buffer].handle;
        let general = vk::ImageLayout::GENERAL;
        let source = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
        let from_outside = (vk::QUEUE_FAMILY_FOREIGN_EXT, self.gpu.family);
        self.work
            .start(|device, commands| {
                turn(device, commands, image, (general, source), from_outside);
                copy_out(device, commands, (image, source), &memory, size);
            })
            .unwrap();
        self.work.wait().unwrap();
        memory.bytes().to_vec()
    }
}

/// One buffer as a terminal makes them, whose shape goes into `ring`.
fn make(gpu: &Arc<Gpu>, layouts: &[u64], ring: &mut CardRing) -> Result<Image, Fault> {
    let mut outside = vk::ExternalMemoryImageCreateInfo::default().handle_types(DMA_BUF);
    let mut any =
        vk::ImageDrmFormatModifierListCreateInfoEXT::default().drm_format_modifiers(layouts);
    // rows that another card can take in too
    let row_pitch = (ring.size.w as u64 * 4).next_multiple_of(256);
    let rows = [vk::SubresourceLayout { row_pitch, ..Default::default() }];
    let mut plain = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
        .drm_format_modifier(PLAIN)
        .plane_layouts(&rows);
    let both = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST;
    let info = Image::info(ring.size)
        .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
        .usage(both)
        .push_next(&mut outside);
    let across = layouts == [PLAIN];
    let info = if across { info.push_next(&mut plain) } else { info.push_next(&mut any) };
    let mut image = Image::bare(gpu, &info)?;
    // SAFETY: the picture is this device's.
    let need = unsafe { gpu.device.get_image_memory_requirements(image.handle) };
    let own = vk::MemoryPropertyFlags::DEVICE_LOCAL;
    let seen = vk::MemoryPropertyFlags::HOST_VISIBLE;
    // main memory, for a card can't reach what lies on another
    let kind = gpu.memory(need.memory_type_bits, if across { seen } else { own }, seen)?;
    let mut only = vk::MemoryDedicatedAllocateInfo::default().image(image.handle);
    let mut export = vk::ExportMemoryAllocateInfo::default().handle_types(DMA_BUF);
    let info = vk::MemoryAllocateInfo::default()
        .allocation_size(need.size)
        .memory_type_index(kind)
        .push_next(&mut only)
        .push_next(&mut export);
    image.bind(&info)?;

    let layouts = ext::image_drm_format_modifier::Device::new(gpu.instance(), &gpu.device);
    let mut which = vk::ImageDrmFormatModifierPropertiesEXT::default();
    // SAFETY: the picture was made with such a layout.
    unsafe { layouts.get_image_drm_format_modifier_properties(image.handle, &mut which) }
        .tried("asking for the layout")?;
    let plane =
        vk::ImageSubresource::default().aspect_mask(vk::ImageAspectFlags::MEMORY_PLANE_0_EXT);
    // SAFETY: as above, and it has one plane.
    let laid = unsafe { gpu.device.get_image_subresource_layout(image.handle, plane) };
    let ask = vk::MemoryGetFdInfoKHR::default().memory(image.memory()).handle_type(DMA_BUF);
    // SAFETY: the memory was made to be exported, and what is answered is ours to close.
    let fd = unsafe {
        let fd = gpu.memory_fd.get_memory_fd(&ask).tried("exporting a buffer")?;
        OwnedFd::from_raw_fd(fd)
    };
    ring.buffers.push(fd);
    (ring.modifier, ring.stride) = (which.drm_format_modifier, laid.row_pitch as u32);
    ring.offset = laid.offset;
    Ok(image)
}

fn is_done(fence: &OwnedFd, limit: i64) -> bool {
    let limit = Timespec { tv_sec: limit, tv_nsec: 0 };
    poll(&mut [PollFd::new(fence, PollFlags::IN)], Some(&limit)) == Ok(1)
}

/// The first pixel that isn't frame `n`'s.
fn wrong(pixels: &[u8], size: Size, n: u64) -> Option<String> {
    let places = (0..size.h).flat_map(|y| (0..size.w).map(move |x| (x, y)));
    let mut both = places.zip(pixels.as_chunks::<4>().0);
    let ((x, y), is) = both.find(|((x, y), is)| **is != Scene::pixel(size, n, *x, *y))?;
    Some(format!("{is:?} at {x},{y} and not {:?}", Scene::pixel(size, n, x, y)))
}

fn found() -> Vec<Found> {
    let found = cards();
    if found.is_empty() {
        eprintln!("skipped: no card here can share its pictures");
    }
    found
}

#[test]
fn what_one_card_draws_another_ones_window_has() {
    for (window, card) in found().iter().flat_map(|w| found().into_iter().map(move |c| (w, c))) {
        let ours = Arc::new(window.open().unwrap());
        let gpu = Arc::new(card.open().unwrap());
        let mut painter = Painter::new(&gpu);
        let sizes = [Size::new(61, 40), Size::new(640, 360), Size::new(1030, 257)];
        for (id, size) in (1..).zip(sizes) {
            let what = format!("{} for {}, {size:?}", card.name, window.name);
            let (shown, ring) = Window::new(&ours, &card, size, id).expect(&what);
            eprintln!("{what}: layout {:#x}, stride {}", ring.modifier, ring.stride);
            painter.take(&ring, 0).expect(&what);
            let scene = Scene::new(&gpu, size).unwrap();
            for n in 0..6u64 {
                let buffer = n as usize % 2;
                let done = painter
                    .draw(buffer, |device, commands, into| scene.draw(n, device, commands, into))
                    .expect(&what);
                assert!(done.is_none_or(|fence| is_done(&fence, 5)), "{what}");
                let wrong = wrong(&shown.pixels(buffer, size), size, n);
                assert_eq!(wrong, None, "{what}, frame {n}");
            }
        }
    }
}

#[test]
fn a_frame_read_back_is_the_one_drawn() {
    for card in found() {
        let gpu = Arc::new(card.open().unwrap());
        let mut painter = Painter::new(&gpu);
        for (n, size) in [(0, Size::new(33, 21)), (7, Size::new(33, 21)), (9, Size::new(640, 3))] {
            let scene = Scene::new(&gpu, size).unwrap();
            let pixels = painter.read_back(size, |device, commands, into| {
                scene.draw(n, device, commands, into);
            });
            assert_eq!(wrong(pixels.unwrap(), size, n), None, "{}, {n}", card.name);
        }
    }
}

/// A device to try buffers on is made for another card's, and for those of a terminal that doesn't
/// say which it has: once for each.
#[test]
fn only_the_buffers_of_another_card_are_tried_first() {
    for card in found() {
        let gpu = Arc::new(card.open().unwrap());
        let mut painter = Painter::new(&gpu);
        let size = Size::new(64, 32);
        let (own, other) = (Some(card.node), Some(card.node + 1));
        let mut shown = Vec::new(); // the buffers belong to it
        let windows = [own, own, None, other, own, None, other];
        let tried: [&[Option<u64>]; 7] =
            [&[], &[], &[None], &[None, other], &[None, other], &[None, other], &[None, other]];
        for ((id, window), tried) in (1..).zip(windows).zip(tried) {
            let (keeps, mut ring) = Window::new(&gpu, &card, size, id).unwrap();
            ring.window = window;
            painter.take(&ring, 0).unwrap();
            assert_eq!(painter.good, tried, "{}, ring {id}", card.name);
            shown.push(keeps);
        }
    }
}

/// The device the program draws with goes on after them, whichever card they are said to be from.
#[test]
fn buffers_that_are_none_are_refused() {
    for card in found() {
        for window in [Some(card.node), None] {
            let what = format!("{}, a window on {window:?}", card.name);
            let gpu = Arc::new(card.open().unwrap());
            let mut painter = Painter::new(&gpu);
            let size = Size::new(640, 360);
            let (_shown, mut ring) = Window::new(&gpu, &card, size, 1).unwrap();
            ring.window = window;
            let good = std::mem::take(&mut ring.buffers);
            // memory that is no card's
            ring.buffers = (0..2)
                .map(|_| {
                    let flags = rustix::fs::MemfdFlags::CLOEXEC;
                    let fd = rustix::fs::memfd_create("no-card", flags).unwrap();
                    rustix::fs::ftruncate(&fd, 4 << 20).unwrap();
                    fd
                })
                .collect();
            assert!(painter.take(&ring, 0).is_err(), "{what}: a file");
            // smaller than they are said to be
            (ring.buffers, ring.size) = (good, Size::new(640, 3600));
            assert!(painter.take(&ring, 0).is_err(), "{what}: too small");
            assert_eq!(painter.good, [], "{what}: known as good");
            ring.size = size;
            painter.take(&ring, 0).expect(&what);
            let scene = Scene::new(&gpu, size).unwrap();
            let drawn =
                painter.draw(1, |device, commands, into| scene.draw(1, device, commands, into));
            assert!(drawn.unwrap().is_none_or(|fence| is_done(&fence, 5)), "{what}");
        }
    }
}
