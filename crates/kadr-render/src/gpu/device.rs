//! Finding a graphics adapter, opening a device on it, and sharing it.
//!
//! Opening a device and compiling Kadr's programs takes a large part of a second,
//! which every export and every still picture paid for while the preview had a
//! device open already. The renderers alive at one time share one
//! ([`shared_gpu`], decision record 0075). Each keeps its own textures: they
//! draw on their own threads without waiting for each other.
//!
//! An OpenGL device is not shared: `wgpu` lets one thread at a time talk to it,
//! waits for the pictures included, and panics when another one waits its turn
//! for more than a second.
//!
//! Nothing here keeps the device open: it closes with the last renderer, on its
//! thread, as it did when each had its own. A device left to the end of the
//! program would be closed while the graphics libraries unload, and crash it.
//! A graphics card's driver itself stays loaded ([`keep_driver_loaded`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use super::pipelines::Pipelines;
use super::transitions::TransitionPrograms;
use crate::renderer::RenderError;

/// Environment variable forcing the software adapter (WARP on Windows, lavapipe
/// on Linux): set it to `software`. Used by continuous integration, which has no GPU.
pub const ADAPTER_ENVIRONMENT_VARIABLE: &str = "KADR_GPU_ADAPTER";

/// An open GPU device and the programs compiled for it.
pub(crate) struct SharedGpu {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    /// A readable description of its adapter.
    pub(crate) adapter_description: String,
    /// The interface through which it is reached.
    backend: wgpu::Backend,
    pub(crate) pipelines: Pipelines,
    transition_programs: OnceLock<TransitionPrograms>,
    /// Set when the system takes the device away (a driver restarted or out of
    /// memory): it never works again.
    is_lost: Arc<AtomicBool>,
}

impl SharedGpu {
    fn open() -> Result<Self, RenderError> {
        let (instance, adapter) = find_adapter()?;
        let adapter_info = adapter.get_info();
        let (device, queue) = open_device(&adapter)?;
        if is_graphics_card(&adapter_info) {
            keep_driver_loaded(instance);
        }
        let is_lost = Arc::new(AtomicBool::new(false));
        let lost_device = Arc::clone(&is_lost);
        device.set_device_lost_callback(move |_, _| lost_device.store(true, Ordering::Release));
        Ok(Self {
            pipelines: Pipelines::create(&device),
            transition_programs: OnceLock::new(),
            device,
            queue,
            adapter_description: format!("GPU: {} ({:?})", adapter_info.name, adapter_info.backend),
            backend: adapter_info.backend,
            is_lost,
        })
    }

    /// The programs of the transitions that combine pictures, compiled the first
    /// time one is drawn.
    pub(crate) fn transition_programs(&self) -> &TransitionPrograms {
        self.transition_programs
            .get_or_init(|| TransitionPrograms::create(&self.device))
    }

    /// Whether several renderers may use the device, each on its thread.
    pub(crate) fn can_be_shared(&self) -> bool {
        self.backend != wgpu::Backend::Gl
    }

    /// Whether the device stopped working for good.
    pub(crate) fn is_lost(&self) -> bool {
        self.is_lost.load(Ordering::Acquire)
    }
}

/// The device the renderers alive share, if there is one.
static OPEN_GPU: Mutex<Weak<SharedGpu>> = Mutex::new(Weak::new());

/// The device of the renderers alive, or a new one if there is none, if it was
/// lost or if it cannot be shared.
pub(crate) fn shared_gpu() -> Result<Arc<SharedGpu>, RenderError> {
    // Held while a device opens: renderers created together wait for it rather
    // than open one each.
    let mut open_gpu = OPEN_GPU.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(gpu) = open_gpu.upgrade()
        && !gpu.is_lost()
    {
        return Ok(gpu);
    }
    let gpu = Arc::new(SharedGpu::open()?);
    if gpu.can_be_shared() {
        *open_gpu = Arc::downgrade(&gpu);
    }
    Ok(gpu)
}

/// Whether the environment asks for the software adapter.
pub(crate) fn software_adapter_requested() -> bool {
    std::env::var(ADAPTER_ENVIRONMENT_VARIABLE)
        .is_ok_and(|value| value.eq_ignore_ascii_case("software"))
}

/// Whether an adapter is a graphics card found without OpenGL. The others (a
/// software renderer) are found by an instance that holds OpenGL's connection to
/// the screen too, which must be closed before the program ends.
fn is_graphics_card(adapter: &wgpu::AdapterInfo) -> bool {
    adapter.backend != wgpu::Backend::Gl
        && matches!(
            adapter.device_type,
            wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu
        )
}

/// Keeps the driver behind `instance` in memory until the program ends.
///
/// Without it, the driver leaves with the last renderer and comes back with the
/// next one, while threads that used it may still be ending: some drivers crash
/// then. Nothing is open on the graphics card meanwhile, and nothing is left to
/// close at the end of the program: a static value is never dropped.
fn keep_driver_loaded(instance: wgpu::Instance) {
    static LOADED_DRIVER: OnceLock<wgpu::Instance> = OnceLock::new();
    LOADED_DRIVER.get_or_init(|| instance);
}

/// The interfaces to graphics drivers searched one at a time, in the order in
/// which `wgpu` prefers them when it searches them all.
const FIRST_SEARCHED_BACKENDS: [wgpu::Backends; 3] = [
    wgpu::Backends::VULKAN,
    wgpu::Backends::METAL,
    wgpu::Backends::DX12,
];

/// The most powerful adapter (or the software one when requested), and the
/// instance it was found by: the one `wgpu` gives when it searches every
/// interface at once, found sooner.
///
/// Searching them all takes most of the time a renderer takes to start: on
/// Windows, DirectX 12 and OpenGL open every graphics card to describe it. A
/// graphics card of its own found by the first interface would be chosen
/// anyway. OpenGL describes the same cards as the others: it is only searched
/// when they found none.
pub(crate) fn find_adapter() -> Result<(wgpu::Instance, wgpu::Adapter), RenderError> {
    if !software_adapter_requested() {
        let mut integrated_adapter = None;
        for backends in FIRST_SEARCHED_BACKENDS {
            if !wgpu::Instance::enabled_backend_features().contains(backends) {
                continue;
            }
            let Ok(found) = most_powerful_adapter_of(backends) else {
                continue;
            };
            match found.1.get_info().device_type {
                wgpu::DeviceType::DiscreteGpu => return Ok(found),
                wgpu::DeviceType::IntegratedGpu => {
                    integrated_adapter.get_or_insert(found);
                }
                _ => {}
            }
        }
        if let Some(adapter) = integrated_adapter {
            return Ok(adapter);
        }
    }
    most_powerful_adapter_of(wgpu::Backends::all())
}

/// The most powerful adapter of `backends`, or their software one when requested,
/// and the instance it was found by.
pub(crate) fn most_powerful_adapter_of(
    backends: wgpu::Backends,
) -> Result<(wgpu::Instance, wgpu::Adapter), RenderError> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: software_adapter_requested(),
        ..Default::default()
    }))
    .map_err(|error| RenderError::NoGraphicsAdapter {
        reason: error.to_string(),
    })?;
    Ok((instance, adapter))
}

/// Opens `adapter` for Kadr's drawings.
fn open_device(adapter: &wgpu::Adapter) -> Result<(wgpu::Device, wgpu::Queue), RenderError> {
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("Kadr renderer"),
        // The smallest common limits, raised to the adapter's texture sizes so
        // 4K and 8K pictures fit.
        required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
        ..Default::default()
    }))
    .map_err(|error| RenderError::NoGraphicsAdapter {
        reason: format!("{} refused to open: {error}", adapter.get_info().name),
    })
}
