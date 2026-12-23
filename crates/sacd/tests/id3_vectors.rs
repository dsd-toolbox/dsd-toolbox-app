//! ID3 tags against mutagen: the expected bytes were made by pysacd's `tagging.id3_bytes`
//! (mutagen 1.48) for these tag sets.

use dsd_toolbox_sacd::id3::{id3_bytes, read_id3, Picture};
use dsd_toolbox_sacd::tags::Tags;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

#[test]
fn v3_many_keys() {
    let mut t = Tags::default();
    t.put("TITLE", ["Café 日本"]);
    t.put("ARTIST", ["A", "B"]);
    t.put("ALBUM", ["X"]);
    t.put("ALBUMARTIST", ["VA"]);
    t.put("DATE", ["2001-02-03"]);
    t.put("GENRE", ["Pop"]);
    t.put("TRACKNUMBER", ["4"]);
    t.put("TRACKTOTAL", ["12"]);
    t.put("DISCNUMBER", ["1"]);
    t.put("DISCTOTAL", ["2"]);
    t.put("COMMENT", ["hello"]);
    t.put("CATALOGNUMBER", ["CAT 1"]);
    t.put("MUSICBRAINZ_ALBUMID", ["abc"]);
    t.put("MUSICBRAINZ_TRACKID", ["tid"]);
    t.put("ISRC", ["USX"]);
    t.put("COMPOSER", ["C"]);
    t.put("ARRANGER", ["Arr"]);
    let got = id3_bytes(&t, None, 3);
    assert_eq!(got, unhex("494433030000000003455449543200000013000001fffe430061006600e9002000e5652c670000545045310000000b000001fffe41002f00420000005452434b0000000d000001fffe34002f0031003200000054414c4200000007000001fffe5800000054504f530000000b000001fffe31002f00320000005444524300000019000001fffe32003000300031002d00300032002d0030003300000054434f4e0000000b000001fffe50006f007000000054434f4d00000007000001fffe430000005450453200000009000001fffe560041000000545352430000000b000001fffe5500530058000000434f4d4d00000016000001656e67fffe0000fffe680065006c006c006f000000554649440000001a0000687474703a2f2f6d75736963627261696e7a2e6f726700746964545858580000001f000001fffe41005200520041004e004700450052000000fffe4100720072000000545858580000002d000001fffe43004100540041004c004f0047004e0055004d004200450052000000fffe4300410054002000310000005458585800000037000001fffe4d00750073006900630042007200610069006e007a00200041006c00620075006d002000490064000000fffe6100620063000000"));
    let back = read_id3(&got);
    assert_eq!(back.first("ALBUM"), "X");
}

#[test]
fn v4_multi_values() {
    let mut t = Tags::default();
    t.put("TITLE", ["Café 日本"]);
    t.put("ARTIST", ["A", "B"]);
    t.put("ALBUM", ["X"]);
    t.put("DATE", ["2001"]);
    t.put("TRACKNUMBER", ["4"]);
    t.put("COMMENT", ["hello"]);
    t.put("CATALOGNUMBER", ["CAT 1"]);
    let got = id3_bytes(&t, None, 4);
    assert_eq!(got, unhex("49443304000000000105544954320000000e000003436166c3a920e697a5e69cac005450453100000005000003410042005452434b00000003000003340054414c4200000003000003580054445243000000060000033230303100434f4d4d0000000b000003656e670068656c6c6f005458585800000015000003434154414c4f474e554d42455200434154203100"));
    let back = read_id3(&got);
    assert_eq!(back.first("ALBUM"), "X");
}

#[test]
fn v3_with_cover() {
    let mut t = Tags::default();
    t.put("TITLE", ["T"]);
    t.put("ALBUM", ["X"]);
    let pic = Picture {
        mime: "image/jpeg".into(),
        data: unhex("ffd8ffe04a504547"),
    };
    let got = id3_bytes(&t, Some(&pic), 3);
    assert_eq!(got, unhex("4944330300000000004f5449543200000007000001fffe5400000054414c4200000007000001fffe580000004150494300000023000001696d6167652f6a7065670003fffe460072006f006e0074000000ffd8ffe04a504547"));
    let back = read_id3(&got);
    assert_eq!(back.first("ALBUM"), "X");
}
