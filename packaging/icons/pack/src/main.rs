//! `icon-pack ico <out.ico> <png>...` and `icon-pack icns <out.icns> <png>...`
//! Each PNG becomes one image of the container, in the order of its pixel size (so the output does not depend on the argument order).
use std::{env, fs::File, io::BufReader, io::BufWriter, process::ExitCode};

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let (kind, out, pngs) = match args.as_slice() {
        [k, o, rest @ ..] if !rest.is_empty() => (k.as_str(), o.as_str(), rest),
        _ => return Err("usage: icon-pack ico|icns <out> <png>...".into()),
    };
    let mut images: Vec<(u32, String)> = Vec::new();
    for p in pngs {
        let img = ico::IconImage::read_png(BufReader::new(File::open(p).map_err(|e| format!("{p}: {e}"))?))
            .map_err(|e| format!("{p}: {e}"))?;
        images.push((img.width(), p.clone()));
    }
    images.sort();
    let w = BufWriter::new(File::create(out).map_err(|e| format!("{out}: {e}"))?);
    match kind {
        "ico" => {
            let mut dir = ico::IconDir::new(ico::ResourceType::Icon);
            for (size, p) in &images {
                if *size > 256 {
                    return Err(format!("{p}: {size} px is too large for .ico (256 max)"));
                }
                let img = ico::IconImage::read_png(BufReader::new(File::open(p).map_err(|e| e.to_string())?)).map_err(|e| e.to_string())?;
                // PNG-compressed entries (Windows Vista and later); the 16 and 24 px entries stay BMP for the oldest shells.
                let entry = if *size >= 32 { ico::IconDirEntry::encode(&img) } else { ico::IconDirEntry::encode_as_bmp(&img) };
                dir.add_entry(entry.map_err(|e| format!("{p}: {e}"))?);
            }
            dir.write(w).map_err(|e| e.to_string())
        }
        "icns" => {
            let mut fam = icns::IconFamily::new();
            for (_, p) in &images {
                let img = icns::Image::read_png(BufReader::new(File::open(p).map_err(|e| e.to_string())?)).map_err(|e| format!("{p}: {e}"))?;
                fam.add_icon(&img).map_err(|e| format!("{p}: {e}"))?;
            }
            fam.write(w).map_err(|e| e.to_string())
        }
        other => Err(format!("unknown kind {other}")),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("icon-pack: {e}");
            ExitCode::FAILURE
        }
    }
}
