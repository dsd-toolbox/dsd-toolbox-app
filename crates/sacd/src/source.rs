//! Where a disc comes from: an ISO image or a PS3 running SACD Ripper. Both are a
//! [`DiscSource`], so listing and copying are the same code for either.
//!
//! A source gives an [`Image`]: a positional byte reader over the 2048-byte sectors (or the
//! raw 2054/2064-byte layouts scarletbook detects). For the PS3 the audio of the wanted
//! areas is first copied into a temporary sparse file, as pysacd does, and read from there.

use crate::error::{Error, Result};
use crate::event::Event;
use crate::ps3::{self, fetch::Area as FetchArea, CancelToken, FetchOptions, Options, RemoteError, Stage};
use scarletbook::toc::Toc;
use scarletbook::{Disc, ReadAt, ReadAtReader, Slot};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A positional reader over a disc image.
pub type Image = Arc<dyn ReadAt + Send + Sync>;

/// An opened disc with scarletbook's reader over the image.
pub type SbDisc = Disc<ReadAtReader<Image>>;

/// Which areas a copy needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    /// Only the TOCs (listing).
    Toc,
    Stereo,
    Multichannel,
    Both,
}

impl Want {
    fn wants(self, slot: Slot) -> bool {
        match self {
            Want::Toc => false,
            Want::Stereo => slot == Slot::TwoChannel,
            Want::Multichannel => slot != Slot::TwoChannel,
            Want::Both => true,
        }
    }
}

/// An image ready to read; a temporary copy is removed when this is dropped.
pub struct Opened {
    pub image: Image,
    /// Where the disc is: a name for messages and the default album title.
    pub name: String,
    cleanup: Option<PathBuf>,
}

impl Opened {
    /// An image that needs no clean-up, for a source of your own.
    pub fn new(image: Image, name: impl Into<String>) -> Opened {
        Opened {
            image,
            name: name.into(),
            cleanup: None,
        }
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        if let Some(p) = self.cleanup.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// What a copy gives a source to report to and ask of.
pub struct Ctx<'a> {
    pub cancel: &'a CancelToken,
    pub events: &'a mut dyn FnMut(Event),
    /// Where a network source puts its temporary copy.
    pub workdir: &'a Path,
}

pub trait DiscSource {
    /// A name for messages.
    fn label(&self) -> String;
    /// Makes the disc readable: its TOCs and the audio of the areas `want` names.
    fn open(&self, want: Want, ctx: &mut Ctx) -> Result<Opened>;
}

/// Opens scarletbook's disc over an image.
pub fn open_disc(image: &Image) -> Result<SbDisc> {
    Disc::open(ReadAtReader::new(Arc::clone(image))).map_err(|e| Error::Disc(format!("not a readable SACD image: {e}")))
}

/// An ISO file.
pub struct IsoSource(pub PathBuf);

impl DiscSource for IsoSource {
    fn label(&self) -> String {
        self.0.display().to_string()
    }
    fn open(&self, _want: Want, _ctx: &mut Ctx) -> Result<Opened> {
        let f = std::fs::File::open(&self.0).map_err(|e| Error::Disc(format!("cannot open {}: {e}", self.0.display())))?;
        let name = self.0.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(Opened {
            image: Arc::new(f),
            name,
            cleanup: None,
        })
    }
}

/// A PS3 running SACD Ripper (TCP port 2002 by default).
pub struct Ps3Source {
    pub host: String,
    pub port: u16,
    pub fetch: FetchOptions,
}

impl Ps3Source {
    pub fn new(host: &str, port: u16) -> Self {
        Ps3Source {
            host: host.into(),
            port,
            fetch: FetchOptions::default(),
        }
    }
    /// `host:port` as the command line gives it, or `None` for a path.
    pub fn parse(spec: &str) -> Option<Self> {
        ps3::parse_address(spec).map(|(h, p)| Ps3Source::new(&h, p))
    }
}

/// The disc in the PS3, read on demand over the network (small reads cached).
pub struct RemoteImage {
    inner: Mutex<RemoteInner>,
    sectors: u64,
}

struct RemoteInner {
    disc: ps3::Disc,
    cache: Option<(u64, Vec<u8>)>,
}

const CHUNK: u64 = 64;

impl RemoteImage {
    pub fn connect(host: &str, port: u16, cancel: &CancelToken) -> std::result::Result<RemoteImage, RemoteError> {
        let disc = ps3::Disc::open(
            host,
            port,
            Options {
                cancel: cancel.clone(),
                ..Options::default()
            },
        )?;
        let sectors = disc.sectors;
        Ok(RemoteImage {
            inner: Mutex::new(RemoteInner { disc, cache: None }),
            sectors,
        })
    }
    pub fn sectors(&self) -> u64 {
        self.sectors
    }
}

impl ReadAt for RemoteImage {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let ss = ps3::SECTOR_SIZE as u64;
        if buf.is_empty() || offset >= self.sectors * ss {
            return Ok(0);
        }
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let lsn = offset / ss;
        let hit = matches!(&g.cache, Some((l, d)) if lsn >= *l && lsn < *l + d.len() as u64 / ss);
        if !hit {
            let n = CHUNK.min(self.sectors - lsn);
            let data = g.disc.client.read_some(lsn, n).map_err(|e| io::Error::other(e.to_string()))?;
            g.cache = Some((lsn, data));
        }
        let (l, d) = g.cache.as_ref().expect("cache filled");
        let start = (offset - l * ss) as usize;
        let n = buf.len().min(d.len() - start);
        buf[..n].copy_from_slice(&d[start..start + n]);
        Ok(n)
    }
    fn size(&self) -> io::Result<u64> {
        Ok(self.sectors * ps3::SECTOR_SIZE as u64)
    }
}

/// The temporary copy: a sparse plain ISO.
struct StagedFile(std::fs::File);

impl ReadAt for StagedFile {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        ReadAt::read_at(&self.0, offset, buf)
    }
    fn size(&self) -> io::Result<u64> {
        ReadAt::size(&self.0)
    }
}

fn fetch_areas(toc: &Toc) -> Vec<FetchArea> {
    toc.areas
        .iter()
        .map(|a| FetchArea {
            kind: a.kind.signature().to_string(),
            toc_start: i64::from(a.toc_lsn),
            track_start: i64::from(a.audio_start_lsn),
            track_end: i64::from(a.audio_end_lsn),
        })
        .collect()
}

impl DiscSource for Ps3Source {
    fn label(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    fn open(&self, want: Want, ctx: &mut Ctx) -> Result<Opened> {
        (ctx.events)(Event::Network {
            stage: Stage::Connecting.as_str(),
            done_sectors: 0,
            total_sectors: 0,
        });
        // The TOCs, read over the network.
        let live = RemoteImage::connect(&self.host, self.port, ctx.cancel)?;
        let total = live.sectors();
        let live: Image = Arc::new(live);
        let (areas, slots): (Vec<FetchArea>, Vec<Slot>) = {
            let disc = open_disc(&live)?;
            (fetch_areas(disc.toc()), disc.toc().areas.iter().map(|a| a.slot).collect())
        };
        drop(live);
        let wanted: Vec<bool> = slots.iter().map(|s| want.wants(*s)).collect();
        let pick = |a: &FetchArea| areas.iter().position(|x| x == a).map(|i| wanted[i]).unwrap_or(false);
        let ranges = ps3::needed_ranges(&areas, total as i64, Some(&pick))?;
        std::fs::create_dir_all(ctx.workdir)?;
        let tmp = ctx.workdir.join(format!(".{}.{}.remote.iso", std::process::id(), nanos()));
        let mut opts = FetchOptions {
            connection: Options {
                cancel: ctx.cancel.clone(),
                ..self.fetch.connection.clone()
            },
            ..FetchOptions::default()
        };
        opts.retries = self.fetch.retries;
        opts.backoff = self.fetch.backoff;
        opts.chunk = self.fetch.chunk;
        opts.min_rate = self.fetch.min_rate;
        opts.grace = self.fetch.grace;
        let events = &mut *ctx.events;
        ps3::fetch(&self.host, self.port, &tmp, Some(&ranges), &opts, &mut |done, todo, stage| {
            events(Event::Network {
                stage: stage.as_str(),
                done_sectors: done,
                total_sectors: todo,
            });
        })?;
        let f = std::fs::File::open(&tmp)?;
        Ok(Opened {
            image: Arc::new(StagedFile(f)),
            name: self.host.clone(),
            cleanup: Some(tmp),
        })
    }
}

fn nanos() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0)
}

/// Salvage: a read that fails is reported to scarletbook as unreadable sectors, which it
/// writes as filler and reports, instead of stopping the copy.
pub struct Salvage(pub Image);

impl ReadAt for Salvage {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        match self.0.read_at(offset, buf) {
            Ok(n) => Ok(n),
            Err(_) => Err(scarletbook::read_at::unreadable_error()),
        }
    }
    fn size(&self) -> io::Result<u64> {
        self.0.size()
    }
}

/// Opens a source from a command-line argument: `host:port` for a PS3, else an ISO path.
pub fn from_spec(spec: &str) -> Box<dyn DiscSource> {
    match Ps3Source::parse(spec) {
        Some(p) => Box::new(p),
        None => Box::new(IsoSource(PathBuf::from(spec))),
    }
}
