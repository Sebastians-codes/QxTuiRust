//! Pictures and memory on a card, and the work done with them.

use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::sync::Arc;

use ash::vk;
use qxtui::Size;
use qxtui::terminal::pictures::CardRing;

use crate::gpu::{DMA_BUF, FORMAT, Fault, Gpu, Tried};

/// All of a picture.
pub const ALL: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};
/// The same where something is copied.
pub const LAYER: vk::ImageSubresourceLayers = vk::ImageSubresourceLayers {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    mip_level: 0,
    base_array_layer: 0,
    layer_count: 1,
};

/// How long the card may take for one frame before it is given up.
const PATIENCE: u64 = 2_000_000_000;

pub fn extent(size: Size) -> vk::Extent3D {
    vk::Extent3D { width: size.w as u32, height: size.h as u32, depth: 1 }
}

/// A picture on the card, with its memory.
pub struct Image {
    pub handle: vk::Image,
    memory: vk::DeviceMemory,
    gpu: Arc<Gpu>,
}

impl Image {
    pub fn info(size: Size) -> vk::ImageCreateInfo<'static> {
        vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(FORMAT)
            .extent(extent(size))
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
    }

    /// A picture nobody else sees.
    pub fn new(gpu: &Arc<Gpu>, size: Size) -> Result<Self, Fault> {
        let both = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST;
        let mut image = Self::bare(gpu, &Self::info(size).usage(both))?;
        // SAFETY: the picture is this device's.
        let need = unsafe { gpu.device.get_image_memory_requirements(image.handle) };
        let own = vk::MemoryPropertyFlags::DEVICE_LOCAL;
        let kind = gpu.memory(need.memory_type_bits, own, own)?;
        let info = vk::MemoryAllocateInfo::default().allocation_size(need.size);
        image.bind(&info.memory_type_index(kind))?;
        Ok(image)
    }

    /// The buffer `fd` of the terminal's `ring`, to be drawn into.
    pub fn of(gpu: &Arc<Gpu>, ring: &CardRing, fd: &OwnedFd) -> Result<Self, Fault> {
        let mut outside = vk::ExternalMemoryImageCreateInfo::default().handle_types(DMA_BUF);
        let planes = [vk::SubresourceLayout {
            offset: ring.offset,
            row_pitch: ring.stride.into(),
            ..Default::default()
        }];
        let mut layout = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
            .drm_format_modifier(ring.modifier)
            .plane_layouts(&planes);
        let info = Self::info(ring.size)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(vk::ImageUsageFlags::TRANSFER_DST)
            .push_next(&mut outside)
            .push_next(&mut layout);
        let mut image = Self::bare(gpu, &info)?;
        // SAFETY: the picture is this device's.
        let need = unsafe { gpu.device.get_image_memory_requirements(image.handle) };
        let mut about = vk::MemoryFdPropertiesKHR::default();
        // SAFETY: `fd` is open for as long as this takes.
        let asked =
            unsafe { gpu.memory_fd.get_memory_fd_properties(DMA_BUF, fd.as_raw_fd(), &mut about) };
        asked.tried("asking what a buffer is")?;
        // a driver takes it at its word when a buffer is said to be larger than it is
        let size = rustix::fs::seek(fd, rustix::fs::SeekFrom::End(0)).unwrap_or(0);
        if size < need.size {
            let why = vk::Result::ERROR_INVALID_EXTERNAL_HANDLE;
            return Err(Fault { what: "a buffer that is too small", why });
        }
        let any = vk::MemoryPropertyFlags::empty();
        let kind = gpu.memory(need.memory_type_bits & about.memory_type_bits, any, any)?;
        let copy = fd.try_clone().map_err(|_| Fault {
            what: "taking in a buffer",
            why: vk::Result::ERROR_TOO_MANY_OBJECTS,
        })?;
        let copy = copy.into_raw_fd();
        let mut only = vk::MemoryDedicatedAllocateInfo::default().image(image.handle);
        let mut import = vk::ImportMemoryFdInfoKHR::default().handle_type(DMA_BUF).fd(copy);
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(need.size)
            .memory_type_index(kind)
            .push_next(&mut only)
            .push_next(&mut import);
        let bound = image.bind(&info);
        if bound.is_err() && image.memory == vk::DeviceMemory::null() {
            // SAFETY: only memory that was made takes the descriptor over.
            drop(unsafe { OwnedFd::from_raw_fd(copy) });
        }
        bound.map(|()| image)
    }

    pub fn bare(gpu: &Arc<Gpu>, info: &vk::ImageCreateInfo<'_>) -> Result<Self, Fault> {
        // SAFETY: what `info` points at lives until the call is over.
        let handle = unsafe { gpu.device.create_image(info, None) }.tried("making a picture")?;
        Ok(Self { handle, memory: vk::DeviceMemory::null(), gpu: gpu.clone() })
    }

    /// Makes the picture's memory and gives it to the picture.
    pub fn bind(&mut self, info: &vk::MemoryAllocateInfo<'_>) -> Result<(), Fault> {
        let device = &self.gpu.device;
        // SAFETY: what `info` points at lives until the call is over; the memory is freed once,
        // with the picture.
        self.memory = unsafe { device.allocate_memory(info, None) }.tried("making memory")?;
        // SAFETY: both are new and belong together.
        let bound = unsafe { device.bind_image_memory(self.handle, self.memory, 0) };
        bound.tried("giving a picture its memory")
    }

    #[cfg(test)]
    pub fn memory(&self) -> vk::DeviceMemory {
        self.memory
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: the work with it is over: whoever owns both drops `Work` first, which waits.
        unsafe {
            self.gpu.device.destroy_image(self.handle, None);
            self.gpu.device.free_memory(self.memory, None);
        }
    }
}

/// Memory that both the card and the processor reach.
pub struct Memory {
    pub handle: vk::Buffer,
    memory: vk::DeviceMemory,
    at: *mut u8,
    len: usize,
    gpu: Arc<Gpu>,
}

// SAFETY: `at` points into memory that only this owns.
unsafe impl Send for Memory {}

impl Memory {
    pub fn new(gpu: &Arc<Gpu>, len: usize) -> Result<Self, Fault> {
        let device = &gpu.device;
        let both = vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST;
        let info = vk::BufferCreateInfo::default().size(len as u64).usage(both);
        // SAFETY: `info` is whole.
        let handle = unsafe { device.create_buffer(&info, None) }.tried("making a buffer")?;
        let (memory, at) = (vk::DeviceMemory::null(), std::ptr::null_mut());
        let mut made = Self { handle, memory, at, len, gpu: gpu.clone() };
        // SAFETY: the buffer is this device's.
        let need = unsafe { device.get_buffer_memory_requirements(handle) };
        let seen = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        let fast = vk::MemoryPropertyFlags::HOST_CACHED;
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(need.size)
            .memory_type_index(gpu.memory(need.memory_type_bits, seen, fast)?);
        // SAFETY: the memory is new, large enough and mapped once; it is freed with the buffer.
        unsafe {
            made.memory = device.allocate_memory(&info, None).tried("making memory")?;
            device
                .bind_buffer_memory(handle, made.memory, 0)
                .tried("giving a buffer its memory")?;
            let all = vk::MemoryMapFlags::empty();
            let at = device.map_memory(made.memory, 0, vk::WHOLE_SIZE, all);
            made.at = at.tried("mapping memory")?.cast();
        }
        Ok(made)
    }

    /// Only while no work with it is under way.
    pub fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: that much is mapped for as long as this is there, and nobody else has it.
        unsafe { std::slice::from_raw_parts_mut(self.at, self.len) }
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: as for a picture.
        unsafe {
            self.gpu.device.destroy_buffer(self.handle, None);
            self.gpu.device.free_memory(self.memory, None);
        }
    }
}

/// Room for one frame's work on the card.
pub struct Work {
    pool: vk::CommandPool,
    commands: vk::CommandBuffer,
    /// Open while the card is at it.
    fence: vk::Fence,
    /// The same for others.
    said: vk::Semaphore,
    gpu: Arc<Gpu>,
}

impl Work {
    pub fn new(gpu: &Arc<Gpu>) -> Result<Self, Fault> {
        let device = &gpu.device;
        let mut work = Self {
            pool: vk::CommandPool::null(),
            commands: vk::CommandBuffer::null(),
            fence: vk::Fence::null(),
            said: vk::Semaphore::null(),
            gpu: gpu.clone(),
        };
        let pool = vk::CommandPoolCreateInfo::default()
            .queue_family_index(gpu.family)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        let closed = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
        let mut others = vk::ExportSemaphoreCreateInfo::default()
            .handle_types(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD);
        let said = vk::SemaphoreCreateInfo::default().push_next(&mut others);
        // SAFETY: what is made here is taken down once, in `drop`, which nulls don't mind.
        unsafe {
            work.pool = device.create_command_pool(&pool, None).tried("making a pool")?;
            work.fence = device.create_fence(&closed, None).tried("making a fence")?;
            work.said = device.create_semaphore(&said, None).tried("making a semaphore")?;
            let info = vk::CommandBufferAllocateInfo::default()
                .command_pool(work.pool)
                .command_buffer_count(1);
            work.commands = device.allocate_command_buffers(&info).tried("making commands")?[0];
        }
        Ok(work)
    }

    /// Until the card is done with it.
    pub fn wait(&self) -> Result<(), Fault> {
        // SAFETY: the fence is this device's.
        unsafe { self.gpu.device.wait_for_fences(&[self.fence], true, PATIENCE) }
            .tried("waiting for the card")
    }

    /// Has the card do what `record` says.
    pub fn start(&self, record: impl FnOnce(&ash::Device, vk::CommandBuffer)) -> Result<(), Fault> {
        self.submit(record, &[])
    }

    /// The same, and answers what can be read when it is done; `None`: it is done.
    pub fn start_and_say(
        &self,
        record: impl FnOnce(&ash::Device, vk::CommandBuffer),
    ) -> Result<Option<OwnedFd>, Fault> {
        self.submit(record, &[self.said])?;
        let ask = vk::SemaphoreGetFdInfoKHR::default()
            .semaphore(self.said)
            .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD);
        // SAFETY: work that signals it was just handed in; asking makes it as new again.
        let fd = unsafe { self.gpu.semaphore_fd.get_semaphore_fd(&ask) }.tried("a sync file")?;
        // SAFETY: the descriptor is ours now; -1 stands for work that is done.
        Ok((fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    fn submit(
        &self,
        record: impl FnOnce(&ash::Device, vk::CommandBuffer),
        say: &[vk::Semaphore],
    ) -> Result<(), Fault> {
        // the terminal can give a buffer back whose frame it passed over while this card is
        // still at it
        self.wait()?;
        let device = &self.gpu.device;
        let commands = [self.commands];
        let once = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        // SAFETY: the card is done with the commands, which only this thread has.
        unsafe {
            device.begin_command_buffer(self.commands, &once).tried("beginning a frame")?;
            record(device, self.commands);
            device.end_command_buffer(self.commands).tried("ending a frame")?;
            device.reset_fences(&[self.fence]).tried("opening a fence")?;
            let info = vk::SubmitInfo::default().command_buffers(&commands).signal_semaphores(say);
            device.queue_submit(self.gpu.queue, &[info], self.fence).tried("handing in a frame")
        }
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        // a card that was lost has no work any more, and one that hangs is past helping
        let _ = self.wait();
        let device = &self.gpu.device;
        // SAFETY: the card is done with all of it.
        unsafe {
            device.destroy_semaphore(self.said, None);
            device.destroy_fence(self.fence, None);
            device.destroy_command_pool(self.pool, None);
        }
    }
}

/// Makes `image` ready for something else once what was done before is over.
pub fn turn(
    device: &ash::Device,
    commands: vk::CommandBuffer,
    image: vk::Image,
    (old, new): (vk::ImageLayout, vk::ImageLayout),
    (from, to): (u32, u32),
) {
    let barrier = vk::ImageMemoryBarrier::default()
        .image(image)
        .subresource_range(ALL)
        .old_layout(old)
        .new_layout(new)
        .src_queue_family_index(from)
        .dst_queue_family_index(to)
        .src_access_mask(vk::AccessFlags::MEMORY_WRITE)
        .dst_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE);
    let (all, none) = (vk::PipelineStageFlags::ALL_COMMANDS, vk::DependencyFlags::empty());
    // SAFETY: the commands are being recorded, and the picture is this device's.
    unsafe { device.cmd_pipeline_barrier(commands, all, all, none, &[], &[], &[barrier]) };
}
