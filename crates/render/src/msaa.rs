//! Decides if edges are smoothed with MSAA.
//!
//! AMD's drivers for Windows before 26.12.1 can hang the whole computer when WebGPU uses it
//! (https://www.amd.com/en/resources/support-articles/faqs/PA-375.html). Browsers don't tell us the
//! version of the driver, so there it is off for everyone with AMD and Windows.

/// How many samples each pixel has.
pub fn samples(device: &wgpu::Device) -> u32 {
    if is_unsafe(device) { 1 } else { 4 }
}

/// Programs for Windows use the same drivers, but nobody has had trouble with ours.
#[cfg(not(target_arch = "wasm32"))]
fn is_unsafe(_: &wgpu::Device) -> bool {
    false
}

#[cfg(target_arch = "wasm32")]
fn is_unsafe(device: &wgpu::Device) -> bool {
    use js_sys::{Reflect, global};

    // `None` with WebGL.
    let Some(device) = device.as_webgpu() else {
        return false;
    };
    // wgpu leaves out the vendor. Older browsers don't have all of these.
    let text = |object: &wasm_bindgen::JsValue, [outer, inner]: [&str; 2]| {
        let outer = Reflect::get(object, &outer.into()).ok()?;
        Reflect::get(&outer, &inner.into()).ok()?.as_string()
    };
    let vendor = text(device.as_ref(), ["adapterInfo", "vendor"]).unwrap_or_default();
    let browser = text(&global(), ["navigator", "userAgent"]).unwrap_or_default();
    hangs(&vendor, &browser)
}

#[cfg(any(target_arch = "wasm32", test))]
fn hangs(vendor: &str, browser: &str) -> bool {
    vendor.eq_ignore_ascii_case("amd") && browser.contains("Windows")
}

#[cfg(test)]
mod tests {
    use super::hangs;

    const WINDOWS: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36";
    const LINUX: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36";

    #[test]
    fn only_amd_on_windows_goes_without_msaa() {
        assert!(hangs("amd", WINDOWS));
        assert!(!hangs("amd", LINUX));
        assert!(!hangs("nvidia", WINDOWS));
        assert!(!hangs("", WINDOWS));
    }
}
