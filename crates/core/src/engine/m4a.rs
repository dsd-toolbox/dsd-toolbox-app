//! A minimal MP4 (`.m4a`) muxer for one ALAC track, with title, artist and album tags.
//! Layout: `ftyp`, `moov` (so players can start at once), `mdat`.

use super::tags::Tags;

fn be32(v: u32) -> [u8; 4] {
    v.to_be_bytes()
}

fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(8 + body.len());
    v.extend_from_slice(&be32(8 + body.len() as u32));
    v.extend_from_slice(kind);
    v.extend_from_slice(body);
    v
}

fn cat(parts: &[Vec<u8>]) -> Vec<u8> {
    parts.concat()
}

fn item(kind: &[u8; 4], text: &str) -> Vec<u8> {
    let mut d = vec![0, 0, 0, 1, 0, 0, 0, 0];
    d.extend_from_slice(text.as_bytes());
    bx(kind, &bx(b"data", &d))
}

// DEDUP: no other MP4 writer yet; if the sacd crate or dsd-measure ever need .m4a output, share this one.
pub struct M4a<'a> {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits: u16,
    /// Frames per packet (the last packet may hold fewer).
    pub packet_frames: u32,
    pub total_frames: u64,
    pub cookie: &'a [u8],
    /// Size in bytes of every packet, in order.
    pub sizes: &'a [u32],
    pub tags: &'a Tags,
}

impl M4a<'_> {
    /// The bytes before the media data: `ftyp` and `moov`, then the `mdat` header.
    pub fn header(&self, data_len: u64) -> Vec<u8> {
        let ftyp = bx(b"ftyp", &cat(&[b"M4A ".to_vec(), vec![0; 4], b"M4A mp42isom\0\0\0\0".to_vec()]));
        let moov_len = self.moov(0).len() as u64;
        let offset = ftyp.len() as u64 + moov_len + 8;
        let moov = self.moov(offset as u32);
        let mut mdat_hdr = Vec::new();
        mdat_hdr.extend_from_slice(&be32((8 + data_len) as u32));
        mdat_hdr.extend_from_slice(b"mdat");
        cat(&[ftyp, moov, mdat_hdr])
    }

    fn moov(&self, chunk_offset: u32) -> Vec<u8> {
        let dur = self.total_frames as u32;
        let rate = self.sample_rate;
        let mut mvhd = vec![0u8; 4];
        mvhd.extend_from_slice(&[0; 8]);
        mvhd.extend_from_slice(&be32(rate));
        mvhd.extend_from_slice(&be32(dur));
        mvhd.extend_from_slice(&be32(0x0001_0000));
        mvhd.extend_from_slice(&[0x01, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        mvhd.extend_from_slice(&MATRIX);
        mvhd.extend_from_slice(&[0; 24]);
        mvhd.extend_from_slice(&be32(2));

        let mut tkhd = vec![0, 0, 0, 3];
        tkhd.extend_from_slice(&[0; 8]);
        tkhd.extend_from_slice(&be32(1));
        tkhd.extend_from_slice(&[0; 4]);
        tkhd.extend_from_slice(&be32(dur));
        tkhd.extend_from_slice(&[0; 8]);
        tkhd.extend_from_slice(&[0, 0, 0, 0, 0x01, 0x00, 0, 0]);
        tkhd.extend_from_slice(&MATRIX);
        tkhd.extend_from_slice(&[0; 8]);

        let mut mdhd = vec![0u8; 4];
        mdhd.extend_from_slice(&[0; 8]);
        mdhd.extend_from_slice(&be32(rate));
        mdhd.extend_from_slice(&be32(dur));
        mdhd.extend_from_slice(&[0x55, 0xC4, 0, 0]);

        let mut hdlr = vec![0u8; 8];
        hdlr.extend_from_slice(b"soun");
        hdlr.extend_from_slice(&[0; 12]);
        hdlr.push(0);

        // sample entry
        let mut alac = vec![0u8; 6];
        alac.extend_from_slice(&[0, 1]);
        alac.extend_from_slice(&[0; 8]);
        alac.extend_from_slice(&self.channels.to_be_bytes());
        alac.extend_from_slice(&self.bits.to_be_bytes());
        alac.extend_from_slice(&[0; 4]);
        alac.extend_from_slice(&if rate < 65536 { be32(rate << 16) } else { [0; 4] });
        let mut cfg = vec![0u8; 4];
        cfg.extend_from_slice(self.cookie);
        alac.extend_from_slice(&bx(b"alac", &cfg));
        let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
        stsd.extend_from_slice(&bx(b"alac", &alac));

        let n = self.sizes.len() as u32;
        let full = self.total_frames / u64::from(self.packet_frames);
        let rest = self.total_frames % u64::from(self.packet_frames);
        let mut stts = vec![0, 0, 0, 0];
        stts.extend_from_slice(&be32(if rest > 0 { 2 } else { 1 }));
        stts.extend_from_slice(&be32(full as u32));
        stts.extend_from_slice(&be32(self.packet_frames));
        if rest > 0 {
            stts.extend_from_slice(&be32(1));
            stts.extend_from_slice(&be32(rest as u32));
        }
        let mut stsc = vec![0, 0, 0, 0];
        stsc.extend_from_slice(&cat(&[be32(1).to_vec(), be32(1).to_vec(), be32(n).to_vec(), be32(1).to_vec()]));
        let mut stsz = vec![0u8; 8];
        stsz.extend_from_slice(&be32(n));
        for s in self.sizes {
            stsz.extend_from_slice(&be32(*s));
        }
        let mut stco = vec![0, 0, 0, 0];
        stco.extend_from_slice(&be32(1));
        stco.extend_from_slice(&be32(chunk_offset));

        let stbl = bx(
            b"stbl",
            &cat(&[
                bx(b"stsd", &stsd),
                bx(b"stts", &stts),
                bx(b"stsc", &stsc),
                bx(b"stsz", &stsz),
                bx(b"stco", &stco),
            ]),
        );
        let dinf = bx(
            b"dinf",
            &bx(b"dref", &cat(&[vec![0, 0, 0, 0, 0, 0, 0, 1], bx(b"url ", &[0, 0, 0, 1])])),
        );
        let minf = bx(b"minf", &cat(&[bx(b"smhd", &[0; 8]), dinf, stbl]));
        let mdia = bx(b"mdia", &cat(&[bx(b"mdhd", &mdhd), bx(b"hdlr", &hdlr), minf]));
        let trak = bx(b"trak", &cat(&[bx(b"tkhd", &tkhd), mdia]));

        let mut ilst = Vec::new();
        if let Some(t) = &self.tags.title {
            ilst.extend(item(b"\xA9nam", t));
        }
        if let Some(t) = &self.tags.artist {
            ilst.extend(item(b"\xA9ART", t));
        }
        if let Some(t) = &self.tags.album {
            ilst.extend(item(b"\xA9alb", t));
        }
        let mut parts = vec![bx(b"mvhd", &mvhd), trak];
        if !ilst.is_empty() {
            let mut mh = vec![0u8; 8];
            mh.extend_from_slice(b"mdir");
            mh.extend_from_slice(b"appl");
            mh.extend_from_slice(&[0; 9]);
            let meta_body = cat(&[vec![0, 0, 0, 0], bx(b"hdlr", &mh), bx(b"ilst", &ilst)]);
            parts.push(bx(b"udta", &bx(b"meta", &meta_body)));
        }
        bx(b"moov", &cat(&parts))
    }
}

const MATRIX: [u8; 36] = [
    0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x40, 0, 0, 0,
];
