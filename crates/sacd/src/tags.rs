//! Tags built from the SACD's own TOC text (pysacd `tagging.base_tags`) and the values the
//! file and directory templates use.

use crate::text::clean_text;
use scarletbook::toc::{Area, Genre, Toc, Track};

/// Vorbis-style tags: key to values, keys in insertion order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags(Vec<(String, Vec<String>)>);

impl Tags {
    pub fn get(&self, key: &str) -> Option<&Vec<String>> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    /// The first value of `key`, or "".
    pub fn first(&self, key: &str) -> &str {
        self.get(key).and_then(|v| v.first()).map_or("", |s| s.as_str())
    }
    pub fn set(&mut self, key: &str, values: Vec<String>) {
        if let Some(e) = self.0.iter_mut().find(|(k, _)| k == key) {
            e.1 = values;
        } else {
            self.0.push((key.to_string(), values));
        }
    }
    /// pysacd's `_put`: the values cleaned; nothing is stored when none is left.
    pub fn put<S: AsRef<str>>(&mut self, key: &str, values: impl IntoIterator<Item = S>) {
        let vals: Vec<String> = values
            .into_iter()
            .map(|v| clean_text(v.as_ref()))
            .filter(|v| !v.is_empty())
            .collect();
        if !vals.is_empty() {
            self.set(key, vals);
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = (&String, &Vec<String>)> {
        self.0.iter().map(|(k, v)| (k, v))
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

pub(crate) const GENRES: [&str; 30] = [
    "Not used",
    "Not defined",
    "Adult Contemporary",
    "Alternative Rock",
    "Children's Music",
    "Classical",
    "Contemporary Christian",
    "Country",
    "Dance",
    "Easy Listening",
    "Erotic",
    "Folk",
    "Gospel",
    "Hip Hop",
    "Jazz",
    "Latin",
    "Musical",
    "New Age",
    "Opera",
    "Operetta",
    "Pop Music",
    "RAP",
    "Reggae",
    "Rock Music",
    "Rhythm & Blues",
    "Sound Effects",
    "Sound Track",
    "Spoken Word",
    "World Music",
    "Blues",
];

fn genre_name(g: Genre) -> String {
    GENRES
        .get(usize::from(g.index))
        .map_or_else(|| format!("Unknown({})", g.index), |s| (*s).to_string())
}

/// The album's catalogue number as a barcode: 12 to 14 digits, not all zeros.
pub fn barcode_of(toc: &Toc) -> Option<String> {
    let s: String = toc.master.album_catalog_number.replace(' ', "");
    let digits = s.chars().all(|c| c.is_ascii_digit());
    (digits && (12..=14).contains(&s.len()) && !s.chars().all(|c| c == '0')).then_some(s)
}

fn norm(s: &str) -> String {
    s.trim().to_lowercase()
}

/// Some masterings store the album title and the album artist the wrong way round (the White Stripes'
/// "Elephant" SACD has title "The White Stripes" and artist "Elephant"). When the album artist matches no
/// track artist, and the album title is the artist all tracks share, the two are swapped back. Returns the
/// album, the album artist and whether it swapped.
pub fn unswap(album: Option<String>, artist: Option<String>, track_artists: &[Option<String>]) -> (Option<String>, Option<String>, bool) {
    let performers: Vec<String> = track_artists.iter().flatten().map(|s| norm(s)).filter(|s| !s.is_empty()).collect();
    let common = match performers.first() {
        Some(f) if performers.iter().all(|p| p == f) => f.clone(),
        _ => return (album, artist, false),
    };
    let (Some(al), Some(ar)) = (album.as_deref(), artist.as_deref()) else {
        return (album, artist, false);
    };
    if !norm(ar).is_empty() && norm(ar) != common && norm(al) == common {
        return (artist, album, true);
    }
    (album, artist, false)
}

/// The album title and album artist of the disc text (album text first, then the disc text), swapped
/// back when the mastering had them reversed; the flag says whether it did.
pub fn album_and_artist(toc: &Toc, area: &Area) -> (Option<String>, Option<String>, bool) {
    let text = &toc.master.text;
    let nonempty = |s: Option<&str>| s.filter(|s| !s.is_empty()).map(str::to_owned);
    let album = nonempty(text.album_title.as_deref()).or_else(|| nonempty(text.disc_title.as_deref()));
    let artist = nonempty(text.album_artist.as_deref()).or_else(|| nonempty(text.disc_artist.as_deref()));
    let performers: Vec<Option<String>> = area.tracks.iter().map(|t| t.text.performer.clone()).collect();
    unswap(album, artist, &performers)
}

/// Tags from the disc's own TOC text for one track (pysacd `base_tags`). `encoder` is the
/// value of the ENCODER tag.
pub fn base_tags(toc: &Toc, area: &Area, track: &Track, encoder: &str) -> Tags {
    let m = &toc.master;
    let text = &m.text;
    let mut t = Tags::default();
    let nonempty = |s: Option<&str>| s.filter(|s| !s.is_empty()).map(str::to_owned);
    let (album, albumartist, _) = album_and_artist(toc, area);
    t.put("ALBUM", album);
    t.put("ALBUMARTIST", albumartist.clone());
    let title = nonempty(track.text.title.as_deref());
    t.put("TITLE", title);
    t.put("ARTIST", nonempty(track.text.performer.as_deref()).or(albumartist));
    t.put("COMPOSER", nonempty(track.text.composer.as_deref()));
    t.put("LYRICIST", nonempty(track.text.songwriter.as_deref()));
    t.put("ARRANGER", nonempty(track.text.arranger.as_deref()));
    t.put("COMMENT", nonempty(track.text.message.as_deref()));
    t.put("ISRC", track.isrc.clone().filter(|s| !s.is_empty()));
    t.put("TRACKNUMBER", [track.number.to_string()]);
    t.put("TRACKTOTAL", [area.tracks.len().to_string()]);
    t.put(
        "DISCNUMBER",
        [(if m.album_sequence_number != 0 { m.album_sequence_number } else { 1 }).to_string()],
    );
    t.put(
        "DISCTOTAL",
        [(if m.album_set_size != 0 { m.album_set_size } else { 1 }).to_string()],
    );
    let d = m.date;
    if d.year != 0 {
        let date = if d.month != 0 && d.day != 0 {
            format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
        } else {
            format!("{:04}", d.year)
        };
        t.put("DATE", [date]);
    }
    let genre = track
        .genre
        .filter(|g| g.index > 1)
        .or_else(|| m.album_genres.iter().copied().find(|g| g.index > 1));
    if let Some(g) = genre {
        t.put("GENRE", [genre_name(g)]);
    }
    t.put(
        "LABEL",
        nonempty(text.album_publisher.as_deref()).or_else(|| nonempty(text.disc_publisher.as_deref())),
    );
    t.put(
        "COPYRIGHT",
        nonempty(text.album_copyright.as_deref()).or_else(|| nonempty(text.disc_copyright.as_deref())),
    );
    t.put("CATALOGNUMBER", [m.disc_catalog_number.clone()]);
    t.put("BARCODE", barcode_of(toc));
    t.put("MEDIA", [if m.hybrid() { "Hybrid SACD" } else { "SACD" }]);
    t.put("ENCODER", [encoder]);
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn performers(n: usize, who: &str) -> Vec<Option<String>> {
        vec![Some(who.to_string()); n]
    }

    #[test]
    fn the_elephant_disc_text_is_swapped_back() {
        // Master_Text of the 2023 Acoustic Sounds "Elephant" SACD: album_title and album_artist reversed
        let (album, artist, swapped) = unswap(
            Some("The White Stripes".into()),
            Some("Elephant".into()),
            &performers(14, "The White Stripes"),
        );
        assert!(swapped);
        assert_eq!(album.as_deref(), Some("Elephant"));
        assert_eq!(artist.as_deref(), Some("The White Stripes"));
    }

    #[test]
    fn a_correct_disc_is_left_alone() {
        let (album, artist, swapped) = unswap(
            Some("Elephant".into()),
            Some("The White Stripes".into()),
            &performers(14, "The White Stripes"),
        );
        assert!(!swapped);
        assert_eq!((album.as_deref(), artist.as_deref()), (Some("Elephant"), Some("The White Stripes")));
    }

    #[test]
    fn a_self_titled_disc_and_a_mixed_artist_disc_are_left_alone() {
        let (a, b, s) = unswap(Some("Blur".into()), Some("Blur".into()), &performers(3, "Blur"));
        assert!(!s && a.as_deref() == Some("Blur") && b.as_deref() == Some("Blur"));
        // tracks by different artists: no common artist, nothing to go on
        let mixed = vec![Some("A".to_string()), Some("B".to_string())];
        let (a, b, s) = unswap(Some("A".into()), Some("Compilation".into()), &mixed);
        assert!(!s && a.as_deref() == Some("A") && b.as_deref() == Some("Compilation"));
        // no track artists at all
        let (_, _, s) = unswap(Some("X".into()), Some("Y".into()), &[None, None]);
        assert!(!s);
    }
}
