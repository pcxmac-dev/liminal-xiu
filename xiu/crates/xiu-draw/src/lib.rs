//! GPU drawing shared by Xiu's terminal and page renderers.

mod device;
pub mod text;

#[cfg(not(target_arch = "wasm32"))]
pub use device::{HeadlessDevice, HeadlessError, headless_device};
pub use device::{device_descriptor, gpu_required, wgpu_backends};
