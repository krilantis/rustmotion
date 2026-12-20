//! Rustmotion command line interface.
//!
//! ```text
//! rustmotion render --out out
//! ```
//!
//! renders the bundled "AI Conglomerate" bumper into `out/plates/` (lossless
//! PNG sequence + `manifest.json`), `out/output.mp4` and `out/output.gif`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rustmotion::demo::AiConglomerate;
use rustmotion::encoder::{encode_gif, encode_mp4, ffmpeg_available, GifSettings, Mp4Settings};
use rustmotion::renderer::{render_plate_sequence, RenderOptions};
use rustmotion::text::FontSet;
use rustmotion::timeline::Composition;
use rustmotion::VERSION;

const DEFAULT_OUT: &str = "out";

/// Parsed command line options.
#[derive(Clone, Debug)]
struct Cli {
    command: String,
    out: PathBuf,
    plates_only: bool,
    transparent: bool,
    no_gif: bool,
    no_mp4: bool,
    font: Option<PathBuf>,
}

impl Default for Cli {
    fn default() -> Self {
        Cli {
            command: "render".to_string(),
            out: PathBuf::from(DEFAULT_OUT),
            plates_only: false,
            transparent: false,
            no_gif: false,
            no_mp4: false,
            font: None,
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cli = match parse_args(&args) {
        Ok(Some(cli)) => cli,
        Ok(None) => {
            print_help();
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("rustmotion: {message}\n");
            eprint!("{}", help_text());
            return ExitCode::from(2);
        }
    };

    match cli.command.as_str() {
        "render" => run_render(&cli),
        "help" => {
            print_help();
            ExitCode::SUCCESS
        }
        "version" => {
            println!("rustmotion {VERSION}");
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("rustmotion: unknown command `{other}`\n");
            eprint!("{}", help_text());
            ExitCode::from(2)
        }
    }
}

/// Parses `args` into a [`Cli`]. Returns `Ok(None)` when help was requested.
fn parse_args(args: &[String]) -> Result<Option<Cli>, String> {
    if args.is_empty() {
        return Ok(None);
    }
    // Leading flags such as --help/-h/-V are treated as commands.
    let mut cli = Cli::default();
    let mut i = 0usize;
    if !args[0].starts_with('-') {
        cli.command = args[0].clone();
        i = 1;
    }

    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => return Ok(None),
            "-V" | "--version" => {
                cli.command = "version".to_string();
                return Ok(Some(cli));
            }
            "--out" | "-o" => {
                i += 1;
                let value = args
                    .get(i)
                    .ok_or_else(|| "`--out` needs a directory path".to_string())?;
                cli.out = PathBuf::from(value);
            }
            "--font" => {
                i += 1;
                let value = args
                    .get(i)
                    .ok_or_else(|| "`--font` needs a path to a TTF/OTF file".to_string())?;
                let path = PathBuf::from(value);
                if !path.is_file() {
                    return Err(format!("font file not found: {}", path.display()));
                }
                cli.font = Some(path);
            }
            "--plates-only" => cli.plates_only = true,
            "--plates" => {
                // `--plates` explicitly requests clean plate export; plates are
                // always written, so this is accepted for scripted clarity.
                cli.plates_only = false;
            }
            "--transparent" | "--alpha" => cli.transparent = true,
            "--no-gif" => cli.no_gif = true,
            "--no-mp4" => cli.no_mp4 = true,
            other if other.starts_with("--out=") => {
                cli.out = PathBuf::from(&other["--out=".len()..]);
            }
            other if other.starts_with("--font=") => {
                let path = PathBuf::from(&other["--font=".len()..]);
                if !path.is_file() {
                    return Err(format!("font file not found: {}", path.display()));
                }
                cli.font = Some(path);
            }
            other => return Err(format!("unrecognised argument `{other}`")),
        }
        i += 1;
    }
    Ok(Some(cli))
}

fn help_text() -> String {
    format!(
        "rustmotion {VERSION} — lean Rust-native video-as-code renderer

USAGE:
    rustmotion render [OPTIONS]

OPTIONS:
    -o, --out <DIR>      Output directory (default: `{DEFAULT_OUT}`)
        --plates-only    Write only the clean PNG plate sequence + manifest.json
        --plates         Explicitly select clean plate export (default behaviour)
        --transparent    Render RGBA plates with a transparent background
                         (foreground overlay for H3 compositing)
        --no-gif         Skip the GIF encode
        --no-mp4         Skip the MP4 encode
        --font <PATH>    Use this TTF/OTF face for display text
    -h, --help           Show this help
    -V, --version        Print the version

DEFAULT OUTPUTS (`rustmotion render --out out`):
    out/plates/plate_0000.png ... plate_NNNN.png   lossless PNG sequence
    out/plates/manifest.json                       sequence metadata for H3
    out/output.mp4                                 H.264 / yuv420p / 30 fps
    out/output.gif                                 two-pass palette GIF, 15 fps
"
    )
}

fn print_help() {
    print!("{}", help_text());
}

fn run_render(cli: &Cli) -> ExitCode {
    match render_command(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("rustmotion: {message}");
            ExitCode::FAILURE
        }
    }
}

fn render_command(cli: &Cli) -> Result<(), String> {
    let composition = AiConglomerate::new();
    let config = composition.config();

    let fonts = FontSet::from_cli(cli.font.as_deref())
        .map_err(|e| format!("could not load fonts: {e}"))?;

    std::fs::create_dir_all(&cli.out)
        .map_err(|e| format!("cannot create {}: {e}", cli.out.display()))?;

    let options = RenderOptions {
        transparent: cli.transparent,
        plate_prefix: "plate".to_string(),
        ..Default::default()
    };

    println!(
        "rustmotion {VERSION} — rendering `{}` ({}x{} @ {} fps, {} frames, {:.2}s{})",
        composition.name(),
        config.width,
        config.height,
        config.fps,
        config.duration_frames,
        config.duration_secs(),
        if cli.transparent { ", transparent plate" } else { "" }
    );

    let start = std::time::Instant::now();
    let manifest = render_plate_sequence(&composition, &fonts, &cli.out, &options)
        .map_err(|e| format!("plate render failed: {e}"))?;
    let plates_dir = cli.out.join("plates");
    println!(
        "  plates: {} frames -> {} (manifest.json, {}) [{:.2}s]",
        manifest.frame_count,
        plates_dir.display(),
        manifest.color_mode,
        start.elapsed().as_secs_f32()
    );

    if cli.plates_only {
        println!("  skipped MP4/GIF (--plates-only)");
        return Ok(());
    }

    let want_mp4 = !cli.no_mp4;
    let want_gif = !cli.no_gif;
    if (want_mp4 || want_gif) && !ffmpeg_available() {
        return Err("ffmpeg is not on PATH; cannot encode MP4/GIF (use --plates-only)".to_string());
    }

    if want_mp4 {
        let mp4_path = cli.out.join("output.mp4");
        let settings = Mp4Settings::default();
        let t0 = std::time::Instant::now();
        encode_mp4(&plates_dir, &options.plate_prefix, config.fps, &mp4_path, &settings)
            .map_err(|e| format!("mp4 encode failed: {e}"))?;
        let size = file_size(&mp4_path);
        println!(
            "  mp4:    {} ({}, crf {}, {}) [{:.2}s]",
            mp4_path.display(),
            human_bytes(size),
            settings.crf,
            settings.pix_fmt,
            t0.elapsed().as_secs_f32()
        );
    } else {
        println!("  mp4:    skipped (--no-mp4)");
    }

    if want_gif {
        let gif_path = cli.out.join("output.gif");
        let settings = GifSettings::default();
        let t0 = std::time::Instant::now();
        encode_gif(&plates_dir, &options.plate_prefix, config.fps, &gif_path, &settings)
            .map_err(|e| format!("gif encode failed: {e}"))?;
        let size = file_size(&gif_path);
        println!(
            "  gif:    {} ({}, {} fps, {}px wide) [{:.2}s]",
            gif_path.display(),
            human_bytes(size),
            settings.fps,
            settings.width,
            t0.elapsed().as_secs_f32()
        );
    } else {
        println!("  gif:    skipped (--no-gif)");
    }

    println!("done in {:.2}s", start.elapsed().as_secs_f32());
    Ok(())
}

fn file_size(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn defaults_render_into_out() {
        let cli = parse_args(&args(&["render"])).unwrap().unwrap();
        assert_eq!(cli.command, "render");
        assert_eq!(cli.out, PathBuf::from("out"));
        assert!(!cli.plates_only);
        assert!(!cli.transparent);
        assert!(!cli.no_gif);
        assert!(!cli.no_mp4);
        assert!(cli.font.is_none());
    }

    #[test]
    fn flags_are_parsed() {
        let cli = parse_args(&args(&[
            "render",
            "--out",
            "/tmp/plates",
            "--plates-only",
            "--transparent",
            "--no-gif",
            "--no-mp4",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(cli.out, PathBuf::from("/tmp/plates"));
        assert!(cli.plates_only);
        assert!(cli.transparent);
        assert!(cli.no_gif);
        assert!(cli.no_mp4);

        let cli = parse_args(&args(&["render", "--out=/tmp/x", "--plates"])).unwrap().unwrap();
        assert_eq!(cli.out, PathBuf::from("/tmp/x"));
        assert!(!cli.plates_only);
    }

    #[test]
    fn help_and_version_short_circuit() {
        assert!(parse_args(&args(&["--help"])).unwrap().is_none());
        assert!(parse_args(&args(&["render", "-h"])).unwrap().is_none());
        let cli = parse_args(&args(&["--version"])).unwrap().unwrap();
        assert_eq!(cli.command, "version");
        assert!(help_text().contains("--transparent"));
        assert!(help_text().contains("manifest.json"));
    }

    #[test]
    fn bad_arguments_error_out() {
        assert!(parse_args(&args(&["render", "--out"])).is_err());
        assert!(parse_args(&args(&["render", "--font"])).is_err());
        assert!(parse_args(&args(&["render", "--font", "/nope/missing.ttf"])).is_err());
        assert!(parse_args(&args(&["render", "--bogus"])).is_err());
    }

    #[test]
    fn font_flag_accepts_known_system_font() {
        let path = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf";
        if Path::new(path).is_file() {
            let cli = parse_args(&args(&["render", "--font", path])).unwrap().unwrap();
            assert_eq!(cli.font, Some(PathBuf::from(path)));
        }
    }

    #[test]
    fn human_bytes_formats() {
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(2048), "2.0 KiB");
        assert_eq!(human_bytes(5 * 1024 * 1024), "5.0 MiB");
    }
}
