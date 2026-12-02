//! The renderers Xiu tries, in order: natively Vulkan first, OpenGL when no Vulkan adapter or
//! surface works; in a browser WebGPU first, WebGL when WebGPU gives no adapter (D10, O6).
//! DirectX and Metal are not renderers Xiu knows: there is no value for them here, and they are
//! not compiled into wgpu (xiu-render's Cargo.toml).

use std::fmt;

/// A renderer Xiu can draw with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RenderBackend {
    Vulkan,
    /// OpenGL (wgpu's GLES backend: WGL on Windows, EGL on Linux).
    Gl,
    /// WebGPU, in a browser.
    WebGpu,
    /// WebGL 2, in a browser (wgpu's GLES backend on the page's canvas).
    WebGl,
}

impl RenderBackend {
    /// The name shown in the title and the log.
    pub fn name(self) -> &'static str {
        match self {
            RenderBackend::Vulkan => "Vulkan",
            RenderBackend::Gl => "OpenGL",
            RenderBackend::WebGpu => "WebGPU",
            RenderBackend::WebGl => "WebGL",
        }
    }
}

impl fmt::Display for RenderBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The environment variable that narrows the order to one renderer for a check
/// (`vulkan` or `gl`); unset, both are tried, Vulkan first.
pub const BACKEND_ENV: &str = "LIMINAL_XIU_BACKEND";

/// The order Xiu tries renderers in, from the value of [`BACKEND_ENV`] (if set).
/// An unknown value is ignored (a warning is logged) and the default order is used.
pub fn attempt_order(choice: Option<&str>) -> Vec<RenderBackend> {
    let default = vec![RenderBackend::Vulkan, RenderBackend::Gl];
    match choice.map(|c| c.trim().to_ascii_lowercase()) {
        None => default,
        Some(c) if c.is_empty() => default,
        Some(c) if c == "vulkan" => vec![RenderBackend::Vulkan],
        Some(c) if c == "gl" || c == "opengl" || c == "gles" => vec![RenderBackend::Gl],
        Some(other) => {
            log::warn!("{BACKEND_ENV}={other:?} is not vulkan or gl: trying Vulkan, then OpenGL");
            default
        }
    }
}

/// The address's query parameter that narrows the browser's order to one renderer for a check
/// (`?backend=webgl` or `?backend=webgpu`); without it both are tried, WebGPU first.
pub const BACKEND_QUERY: &str = "backend";

/// The order a browser tries renderers in, from the value of [`BACKEND_QUERY`] (if given).
/// An unknown value is ignored (a warning is logged) and the default order is used.
pub fn web_attempt_order(choice: Option<&str>) -> Vec<RenderBackend> {
    let default = vec![RenderBackend::WebGpu, RenderBackend::WebGl];
    match choice.map(|c| c.trim().to_ascii_lowercase()) {
        None => default,
        Some(c) if c.is_empty() => default,
        Some(c) if c == "webgpu" => vec![RenderBackend::WebGpu],
        Some(c) if c == "webgl" || c == "gl" => vec![RenderBackend::WebGl],
        Some(other) => {
            log::warn!(
                "{BACKEND_QUERY}={other:?} is not webgpu or webgl: trying WebGPU, then WebGL"
            );
            default
        }
    }
}

/// The value of one parameter in an address's query ("?a=1&backend=webgl"), as given.
pub fn query_value<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query
        .trim_start_matches('?')
        .split('&')
        .filter_map(|pair| pair.split_once('=').or(Some((pair, ""))))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vulkan_is_tried_before_opengl() {
        assert_eq!(
            attempt_order(None),
            vec![RenderBackend::Vulkan, RenderBackend::Gl]
        );
        assert_eq!(
            attempt_order(Some("")),
            vec![RenderBackend::Vulkan, RenderBackend::Gl]
        );
    }

    #[test]
    fn a_check_can_narrow_the_order_to_one_renderer() {
        assert_eq!(attempt_order(Some("gl")), vec![RenderBackend::Gl]);
        assert_eq!(attempt_order(Some(" OpenGL ")), vec![RenderBackend::Gl]);
        assert_eq!(attempt_order(Some("vulkan")), vec![RenderBackend::Vulkan]);
    }

    #[test]
    fn directx_or_metal_asked_for_still_gives_vulkan_then_opengl() {
        for asked in ["dx12", "directx", "metal", "webgpu"] {
            assert_eq!(
                attempt_order(Some(asked)),
                vec![RenderBackend::Vulkan, RenderBackend::Gl],
                "{asked}"
            );
        }
    }

    #[test]
    fn the_names_shown_are_the_four_renderers() {
        assert_eq!(RenderBackend::Vulkan.to_string(), "Vulkan");
        assert_eq!(RenderBackend::Gl.to_string(), "OpenGL");
        assert_eq!(RenderBackend::WebGpu.to_string(), "WebGPU");
        assert_eq!(RenderBackend::WebGl.to_string(), "WebGL");
    }

    #[test]
    fn a_browser_tries_webgpu_before_webgl() {
        let both = vec![RenderBackend::WebGpu, RenderBackend::WebGl];
        assert_eq!(web_attempt_order(None), both);
        assert_eq!(web_attempt_order(Some("")), both);
        assert_eq!(web_attempt_order(Some("WebGL")), vec![RenderBackend::WebGl]);
        assert_eq!(
            web_attempt_order(Some("webgpu")),
            vec![RenderBackend::WebGpu]
        );
        assert_eq!(web_attempt_order(Some("vulkan")), both);
    }

    #[test]
    fn a_query_parameter_is_read_from_the_address() {
        assert_eq!(query_value("?backend=webgl", "backend"), Some("webgl"));
        assert_eq!(
            query_value("?a=1&backend=webgpu&b", "backend"),
            Some("webgpu")
        );
        assert_eq!(query_value("?backend", "backend"), Some(""));
        assert_eq!(query_value("", "backend"), None);
        assert_eq!(query_value("?backends=x", "backend"), None);
    }
}
