//! FFmpeg-backed encoding for MP4 (H.264/yuv420p) and GIF (two-pass palette).
//!
//! The encoder shells out to `ffmpeg` with a deterministic argument list and
//! feeds it the already-encoded PNG plate sequence, so the video is always
//! derived from exactly the same frames that were exported as plates.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Encoding errors.
#[derive(Debug)]
pub enum EncodeError {
    /// `ffmpeg` could not be spawned.
    Spawn { program: String, source: io::Error },
    /// `ffmpeg` exited non-zero.
    Failed {
        program: String,
        args: Vec<String>,
        status: Option<i32>,
        stderr: String,
    },
    /// An input path was missing.
    MissingInput(PathBuf),
}

impl std::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EncodeError::Spawn { program, source } => {
                write!(f, "failed to run {program}: {source} (is ffmpeg installed?)")
            }
            EncodeError::Failed {
                program,
                args,
                status,
                stderr,
            } => write!(
                f,
                "{program} exited with status {:?}\n  args: {}\n  stderr: {}",
                status,
                args.join(" "),
                stderr.trim()
            ),
            EncodeError::MissingInput(path) => {
                write!(f, "required input is missing: {}", path.display())
            }
        }
    }
}

impl std::error::Error for EncodeError {}

/// Settings for MP4 (H.264) export.
#[derive(Clone, Debug)]
pub struct Mp4Settings {
    /// Constant rate factor (18 is visually transparent for most content).
    pub crf: u32,
    /// x264 speed/efficiency preset.
    pub preset: String,
    /// Pixel format; yuv420p is universally playable.
    pub pix_fmt: String,
}

impl Default for Mp4Settings {
    fn default() -> Self {
        Mp4Settings {
            crf: 18,
            preset: "slow".to_string(),
            pix_fmt: "yuv420p".to_string(),
        }
    }
}

/// Settings for GIF export.
#[derive(Clone, Debug)]
pub struct GifSettings {
    /// Output frames per second (decoupled from the source fps).
    pub fps: u32,
    /// Downscaled output width in pixels; height follows the source aspect.
    pub width: u32,
    /// Palettegen statistics mode: `diff`, `single`, or `full`.
    pub stats_mode: String,
}

impl Default for GifSettings {
    fn default() -> Self {
        GifSettings {
            fps: 15,
            width: 640,
            stats_mode: "diff".to_string(),
        }
    }
}

/// Runs `ffmpeg` with the given arguments, capturing stderr for diagnostics.
///
/// Arguments are passed directly (never through a shell), so paths with spaces
/// or shell metacharacters are safe.
pub fn run_ffmpeg(args: &[String]) -> Result<(), EncodeError> {
    let program = "ffmpeg".to_string();
    let output = Command::new(&program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|source| EncodeError::Spawn {
            program: program.clone(),
            source,
        })?;

    if output.status.success() {
        return Ok(());
    }
    Err(EncodeError::Failed {
        program,
        args: args.to_vec(),
        status: output.status.code(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
    })
}

/// Builds the ffmpeg arguments for H.264 MP4 export from a PNG sequence.
///
/// Kept separate from execution so the flag set can be unit tested.
pub fn mp4_args(plates_dir: &Path, prefix: &str, fps: u32, output: &Path, settings: &Mp4Settings) -> Vec<String> {
    let pattern = plates_dir
        .join(format!("{prefix}_%04d.png"))
        .to_string_lossy()
        .to_string();
    vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-framerate".to_string(),
        fps.to_string(),
        "-i".to_string(),
        pattern,
        "-c:v".to_string(),
        "libx264".to_string(),
        "-preset".to_string(),
        settings.preset.clone(),
        "-crf".to_string(),
        settings.crf.to_string(),
        "-pix_fmt".to_string(),
        settings.pix_fmt.clone(),
        "-r".to_string(),
        fps.to_string(),
        "-movflags".to_string(),
        "+faststart".to_string(),
        "-an".to_string(),
        output.to_string_lossy().to_string(),
    ]
}

/// Builds the two-pass palettegen/paletteuse filtergraph for GIF export.
///
/// The filtergraph scales to `width` and samples at `fps`, generates an
/// optimal palette, then maps the same stream through it.
pub fn gif_filtergraph(fps: u32, width: u32, stats_mode: &str) -> String {
    format!(
        "fps={fps},scale={width}:-1:flags=lanczos,split[s0][s1];[s0]palettegen=stats_mode={stats_mode}[p];[s1][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle"
    )
}

/// Builds the ffmpeg arguments for two-pass GIF export.
pub fn gif_args(plates_dir: &Path, prefix: &str, source_fps: u32, output: &Path, settings: &GifSettings) -> Vec<String> {
    let pattern = plates_dir
        .join(format!("{prefix}_%04d.png"))
        .to_string_lossy()
        .to_string();
    // Pass 1: render the palette into a temp file next to the output.
    let filter = format!(
        "fps={},scale={}:-1:flags=lanczos,split[s0][s1];[s0]palettegen=stats_mode={}[p];[s1][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle",
        settings.fps, settings.width, settings.stats_mode
    );
    vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-framerate".to_string(),
        source_fps.to_string(),
        "-i".to_string(),
        pattern,
        "-filter_complex".to_string(),
        filter,
        "-loop".to_string(),
        "0".to_string(),
        output.to_string_lossy().to_string(),
    ]
}

/// Encodes the plate sequence in `plates_dir` into `<out>/output.mp4`.
pub fn encode_mp4(
    plates_dir: &Path,
    prefix: &str,
    fps: u32,
    output: &Path,
    settings: &Mp4Settings,
) -> Result<(), EncodeError> {
    let first = plates_dir.join(format!("{prefix}_0000.png"));
    if !first.is_file() {
        return Err(EncodeError::MissingInput(first));
    }
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent).map_err(|source| EncodeError::Spawn {
            program: "create_dir_all".to_string(),
            source,
        })?;
    }
    let args = mp4_args(plates_dir, prefix, fps, output, settings);
    run_ffmpeg(&args)
}

/// Encodes the plate sequence in `plates_dir` into `<out>/output.gif`.
///
/// The filtergraph does the two-pass palettegen/paletteuse inside a single
/// ffmpeg invocation via `split`, which is the standard way to get a crisp
/// adaptive palette without writing an intermediate palette PNG.
pub fn encode_gif(
    plates_dir: &Path,
    prefix: &str,
    fps: u32,
    output: &Path,
    settings: &GifSettings,
) -> Result<(), EncodeError> {
    let first = plates_dir.join(format!("{prefix}_0000.png"));
    if !first.is_file() {
        return Err(EncodeError::MissingInput(first));
    }
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent).map_err(|source| EncodeError::Spawn {
            program: "create_dir_all".to_string(),
            source,
        })?;
    }
    let args = gif_args(plates_dir, prefix, fps, output, settings);
    run_ffmpeg(&args)
}

/// True when `ffmpeg` is available on `PATH`.
pub fn ffmpeg_available() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mp4_args_contain_required_flags() {
        let args = mp4_args(
            Path::new("/tmp/out/plates"),
            "plate",
            30,
            Path::new("/tmp/out/output.mp4"),
            &Mp4Settings::default(),
        );
        let joined = args.join(" ");
        assert!(joined.contains("-framerate 30"));
        assert!(joined.contains("/tmp/out/plates/plate_%04d.png"));
        assert!(joined.contains("-c:v libx264"));
        assert!(joined.contains("-crf 18"));
        assert!(joined.contains("-pix_fmt yuv420p"));
        assert!(joined.contains("-movflags +faststart"));
        assert!(joined.ends_with("/tmp/out/output.mp4"));
        // No shell interpolation anywhere.
        assert!(!joined.contains("sh -c"));
    }

    #[test]
    fn gif_args_use_palettegen_and_paletteuse() {
        let settings = GifSettings::default();
        let args = gif_args(
            Path::new("/tmp/out/plates"),
            "plate",
            30,
            Path::new("/tmp/out/output.gif"),
            &settings,
        );
        let joined = args.join(" ");
        assert!(joined.contains("palettegen"));
        assert!(joined.contains("paletteuse"));
        assert!(joined.contains("fps=15"));
        assert!(joined.contains("scale=640:-1"));
        assert!(joined.ends_with("/tmp/out/output.gif"));

        let filter = gif_filtergraph(15, 640, "diff");
        assert!(filter.contains("fps=15"));
        assert!(filter.contains("palettegen=stats_mode=diff"));
    }

    #[test]
    fn missing_plates_are_reported() {
        let dir = std::env::temp_dir().join("rustmotion-no-such-plates-dir");
        let err = encode_mp4(dir.as_path(), "plate", 30, dir.join("o.mp4").as_path(), &Mp4Settings::default())
            .unwrap_err();
        assert!(matches!(err, EncodeError::MissingInput(_)));
        let err = encode_gif(dir.as_path(), "plate", 30, dir.join("o.gif").as_path(), &GifSettings::default())
            .unwrap_err();
        assert!(matches!(err, EncodeError::MissingInput(_)));
        assert!(err.to_string().contains("missing"));
    }

    #[test]
    fn ffmpeg_is_available_in_this_environment() {
        assert!(ffmpeg_available(), "ffmpeg must be installed for video export");
    }
}
