mod transfer;

use anyhow::{ensure, Result};
use std::{fs::File, path::Path, time::Instant};
pub use transfer::Readback;
use wgpu as w;

impl Readback {
    pub fn save(
        self,
        device: &w::Device,
        submission: w::SubmissionIndex,
        deadline: Instant,
        path: &Path,
    ) -> Result<Option<String>> {
        let [width, height] = self.size();
        let data = self.pixels(device, submission, deadline)?;
        #[cfg(feature = "window-check")]
        let digest = (std::env::var_os("EXA_R10_NATIVE_UTILITY").is_some()
            || std::env::var_os("EXA_R10_NATIVE_HORIZON").is_some()
            || crate::check::life_layout()
            || std::env::var_os("EXA_R10_NATIVE_QUALITY").is_some()
            || std::env::var_os("EXA_R10_NATIVE_DROPS").is_some()
            || crate::check::station::active())
        .then(|| sha256(&data));
        #[cfg(not(feature = "window-check"))]
        let digest = None;
        let mut png = png::Encoder::new(File::create_new(path)?, width, height);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        let mut writer = png.write_header()?;
        writer.write_image_data(&data)?;
        writer.finish()?;
        ensure!(Instant::now() < deadline, "Screenshot write timeout");
        Ok(digest)
    }
}

#[cfg(feature = "window-check")]
pub(crate) fn sha256(data: &[u8]) -> String {
    use ring::digest::{digest, SHA256};
    use std::fmt::Write;
    let mut text = String::with_capacity(64);
    for byte in digest(&SHA256, data).as_ref() {
        write!(text, "{byte:02x}").unwrap();
    }
    text
}

#[cfg(feature = "window-check")]
#[test]
fn utility_hashes_tight_rgba_including_alpha_in_row_order() {
    let rows = [1, 2, 3, 4, 99, 99, 99, 99, 5, 6, 7, 8, 99, 99, 99, 99];
    let hash = sha256(&transfer::rgba(&rows, 8, 1, true));
    assert_eq!(
        hash,
        "cae87030276ce0b124623e4799aef1de51a30c80f5525cc8c91c7236a66681e3"
    );
    assert_ne!(hash, sha256(&rows));
    assert_ne!(hash, sha256(&transfer::rgba(&rows, 8, 1, false)));
    assert_ne!(hash, sha256(&[7, 6, 5, 8, 3, 2, 1, 4]));
    assert_ne!(hash, sha256(&[3, 2, 1, 0, 7, 6, 5, 0]));
}
