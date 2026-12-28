//! The cards there are, and a device on one of them.

use std::ffi::CStr;
use std::fmt;
use std::sync::Arc;

use ash::{ext, khr, vk};
use qxtui::terminal::pictures::Card;

/// Blue first, as the terminal's buffers always are.
pub const FORMAT: vk::Format = vk::Format::B8G8R8A8_UNORM;
pub const DMA_BUF: vk::ExternalMemoryHandleTypeFlags =
    vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;

/// What a device needs to take in buffers of another program and to say when it is done.
const NEEDED: [&CStr; 6] = [
    khr::external_memory_fd::NAME,
    ext::external_memory_dma_buf::NAME,
    ext::image_drm_format_modifier::NAME,
    khr::external_semaphore_fd::NAME,
    ext::queue_family_foreign::NAME,
    ext::physical_device_drm::NAME,
];

/// What Vulkan didn't do.
#[derive(Clone, Copy, Debug)]
pub struct Fault {
    pub what: &'static str,
    pub why: vk::Result,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.what, self.why)
    }
}

impl std::error::Error for Fault {}

/// Names what was tried.
pub trait Tried<T> {
    fn tried(self, what: &'static str) -> Result<T, Fault>;
}

impl<T> Tried<T> for Result<T, vk::Result> {
    fn tried(self, what: &'static str) -> Result<T, Fault> {
        self.map_err(|why| Fault { what, why })
    }
}

struct Loaded {
    instance: ash::Instance,
    /// Vulkan itself, which has to stay for as long as anything of it is used.
    _entry: ash::Entry,
}

impl Drop for Loaded {
    fn drop(&mut self) {
        // SAFETY: every device holds on to this, so none is left.
        unsafe { self.instance.destroy_instance(None) };
    }
}

/// A card that can draw into buffers of another program.
#[derive(Clone)]
pub struct Found {
    pub name: String,
    /// Its render node, by which a terminal names its own card too.
    pub(crate) node: u64,
    modifiers: Vec<u64>,
    /// The queues that draw.
    family: u32,
    physical: vk::PhysicalDevice,
    loaded: Arc<Loaded>,
}

/// The cards that can do it; none where there is no Vulkan.
pub fn cards() -> Vec<Found> {
    // SAFETY: loading a library runs its code, and the system's Vulkan is trusted with that.
    let Ok(entry) = (unsafe { ash::Entry::load() }) else { return Vec::new() };
    let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_2);
    let info = vk::InstanceCreateInfo::default().application_info(&app);
    // SAFETY: what `info` points at lives until the call is over.
    let Ok(instance) = (unsafe { entry.create_instance(&info, None) }) else { return Vec::new() };
    let loaded = Arc::new(Loaded { instance, _entry: entry });
    // SAFETY: the instance is there.
    let all = unsafe { loaded.instance.enumerate_physical_devices() }.unwrap_or_default();
    all.into_iter().filter_map(|physical| Found::look(&loaded, physical)).collect()
}

impl Found {
    fn look(loaded: &Arc<Loaded>, physical: vk::PhysicalDevice) -> Option<Self> {
        let instance = &loaded.instance;
        // SAFETY: `physical` is one of this instance's.
        let extensions = unsafe { instance.enumerate_device_extension_properties(physical) };
        let extensions = extensions.ok()?;
        let has = |name: &CStr| {
            extensions.iter().any(|e| e.extension_name_as_c_str().is_ok_and(|e| e == name))
        };
        if !NEEDED.into_iter().all(has) {
            return None;
        }
        let mut drm = vk::PhysicalDeviceDrmPropertiesEXT::default();
        let mut about = vk::PhysicalDeviceProperties2::default().push_next(&mut drm);
        // SAFETY: as above, and it has the extension that fills in `drm`.
        unsafe { instance.get_physical_device_properties2(physical, &mut about) };
        let about = about.properties;
        let name = about.device_name_as_c_str().ok()?.to_string_lossy().into_owned();
        // SAFETY: as above.
        let families = unsafe { instance.get_physical_device_queue_family_properties(physical) };
        let family = families.iter().position(|f| f.queue_flags.contains(vk::QueueFlags::GRAPHICS));
        let node = rustix::fs::makedev(drm.render_major as u32, drm.render_minor as u32);
        let mut found = Self {
            name,
            node,
            modifiers: Vec::new(),
            family: family? as u32,
            physical,
            loaded: loaded.clone(),
        };
        found.modifiers = found.layouts();
        (drm.has_render == vk::TRUE && !found.modifiers.is_empty()).then_some(found)
    }

    /// The layouts with one plane that the card can copy into when another program made them.
    /// To draw into them otherwise, ask for what that needs, here and in `Image::of`.
    fn layouts(&self) -> Vec<u64> {
        let instance = &self.loaded.instance;
        let ask = |list: &mut vk::DrmFormatModifierPropertiesListEXT<'_>| {
            let mut about = vk::FormatProperties2::default().push_next(list);
            // SAFETY: `list` has as much room as it says, and the card has the extension.
            unsafe {
                instance.get_physical_device_format_properties2(self.physical, FORMAT, &mut about);
            }
        };
        let mut list = vk::DrmFormatModifierPropertiesListEXT::default();
        ask(&mut list);
        let count = list.drm_format_modifier_count as usize;
        let mut all = vec![vk::DrmFormatModifierPropertiesEXT::default(); count];
        let mut list = vk::DrmFormatModifierPropertiesListEXT::default()
            .drm_format_modifier_properties(&mut all);
        ask(&mut list);
        let copies = vk::FormatFeatureFlags::TRANSFER_DST;
        all.iter()
            .filter(|m| m.drm_format_modifier_plane_count == 1)
            .filter(|m| m.drm_format_modifier_tiling_features.contains(copies))
            .map(|m| m.drm_format_modifier)
            .filter(|&m| self.takes(m))
            .collect()
    }

    /// Whether the card says it can take in a picture of this layout.
    fn takes(&self, modifier: u64) -> bool {
        let mut layout = vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::default()
            .drm_format_modifier(modifier)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let mut from = vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(DMA_BUF);
        let ask = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(FORMAT)
            .ty(vk::ImageType::TYPE_2D)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(vk::ImageUsageFlags::TRANSFER_DST)
            .push_next(&mut layout)
            .push_next(&mut from);
        let mut outside = vk::ExternalImageFormatProperties::default();
        let mut about = vk::ImageFormatProperties2::default().push_next(&mut outside);
        // SAFETY: all that is asked with and for lives here.
        let known = unsafe {
            self.loaded.instance.get_physical_device_image_format_properties2(
                self.physical,
                &ask,
                &mut about,
            )
        };
        let can = outside.external_memory_properties.external_memory_features;
        known.is_ok() && can.contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE)
    }

    /// What the terminal is to know of it.
    pub fn card(&self) -> Card {
        Card { device: self.node, modifiers: self.modifiers.clone() }
    }

    /// A device of its own on this card.
    pub fn open(&self) -> Result<Gpu, Fault> {
        let instance = &self.loaded.instance;
        let family = self.family;
        let queues = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(family)
            .queue_priorities(&[1.0])];
        let extensions = NEEDED.map(CStr::as_ptr);
        let info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(&extensions);
        // SAFETY: the card has these extensions and this family, and `info` points at what lives.
        let device = unsafe { instance.create_device(self.physical, &info, None) };
        let device = device.tried("opening the card")?;
        // SAFETY: the device was made with one queue of this family.
        let queue = unsafe { device.get_device_queue(family, 0) };
        // SAFETY: the card is one of this instance's.
        let memory = unsafe { instance.get_physical_device_memory_properties(self.physical) };
        Ok(Gpu {
            memory_fd: khr::external_memory_fd::Device::new(instance, &device),
            semaphore_fd: khr::external_semaphore_fd::Device::new(instance, &device),
            memory,
            family,
            queue,
            device,
            found: self.clone(),
        })
    }
}

/// A device on a card. One thread at a time draws with it.
pub struct Gpu {
    pub found: Found,
    pub(crate) device: ash::Device,
    pub(crate) queue: vk::Queue,
    pub(crate) family: u32,
    pub(crate) memory_fd: khr::external_memory_fd::Device,
    pub(crate) semaphore_fd: khr::external_semaphore_fd::Device,
    memory: vk::PhysicalDeviceMemoryProperties,
}

impl Gpu {
    #[cfg(test)]
    pub(crate) fn instance(&self) -> &ash::Instance {
        &self.found.loaded.instance
    }

    /// A kind of memory out of `bits` with all of `want`, and with `rather` if there is one.
    pub(crate) fn memory(
        &self,
        bits: u32,
        want: vk::MemoryPropertyFlags,
        rather: vk::MemoryPropertyFlags,
    ) -> Result<u32, Fault> {
        let find = |want| {
            let mut kinds = self.memory.memory_types_as_slice().iter().zip(0u32..);
            kinds.find(|(kind, n)| bits >> n & 1 == 1 && kind.property_flags.contains(want))
        };
        let (_, found) = find(want | rather).or_else(|| find(want)).ok_or(Fault {
            what: "looking for memory",
            why: vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        })?;
        Ok(found)
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        // SAFETY: everything made with the device holds on to this, so nothing is left.
        unsafe { self.device.destroy_device(None) };
    }
}
