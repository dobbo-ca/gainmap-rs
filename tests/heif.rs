//! HEIF and AVIF through `read`: the `tmap` item, the Apple auxiliary image, the base image of a
//! `tmap` primary, and damaged files.

mod common;

use common::*;
use gainmap::{Codec, Container, Kind, Location};

fn read(data: &[u8]) -> Result<gainmap::GainMapImage, gainmap::Error> {
    gainmap::read(data, &limits(), &no_cancel())
}

#[test]
fn avif_tmap_gain_map() {
    let data = avif_tmap(0);
    let img = read(&data).unwrap();
    assert_eq!(img.container, Container::Avif);
    // The primary item is the `tmap` item; the base is its first input.
    assert_eq!(img.base.location, Location::Item(1));
    assert_eq!(img.base.codec, Codec::Av1);
    assert_eq!(
        (img.base.width, img.base.height, img.base.components),
        (64, 48, 3)
    );
    let g = img.gain_map.as_ref().unwrap();
    assert_eq!(g.kind, Kind::Iso);
    assert_eq!(g.image.location, Location::Item(2));
    assert_eq!((g.image.width, g.image.height), (32, 24));
    assert!(g.xmp.is_none() && g.apple.is_none() && g.primary_version.is_none());
    assert!(g.issues.is_empty(), "{:?}", g.issues);
    let iso = g.iso.unwrap();
    assert!(iso.common_denominator());
    let m = g.metadata.as_ref().unwrap();
    assert_eq!(m.alternate_hdr_headroom, 3.0);
    assert_eq!(m.gain_map_max, [2.0; 3]);
    assert_eq!(m.gamma, [1.0; 3]);
    assert_eq!(m.base_offset, [15f32 / 1000f32; 3]);
    assert!(!m.multichannel && m.use_base_colour_space == iso.use_base_colour_space());
    // The coded bytes of the two items, and the graph.
    let base = img
        .coded_bytes(&data, &img.base, &limits(), &no_cancel())
        .unwrap();
    assert_eq!(&*base, &[1u8; 4]);
    let gm = img
        .coded_bytes(&data, &g.image, &limits(), &no_cancel())
        .unwrap();
    assert_eq!(&*gm, &[2u8; 4]);
    assert_eq!(img.heif().unwrap().primary, 3);
}

#[test]
fn tmap_with_an_unknown_version_keeps_the_gain_map() {
    let img = read(&avif_tmap(1)).unwrap();
    let g = img.gain_map.unwrap();
    assert!(g.metadata.is_none() && g.iso.is_none());
    assert!(g.issues.contains(&"tmap-version"));
}

#[test]
fn apple_gain_map() {
    let data = heic_apple();
    let img = read(&data).unwrap();
    assert_eq!(img.container, Container::Heif);
    assert_eq!(img.base.codec, Codec::Hevc);
    assert_eq!(
        (img.base.width, img.base.height, img.base.components),
        (64, 48, 3)
    );
    let g = img.gain_map.unwrap();
    assert_eq!(g.kind, Kind::Apple);
    assert_eq!(g.image.location, Location::Item(2));
    let a = g.apple.unwrap();
    assert_eq!(a.version.as_deref(), Some("65536"));
    assert_eq!(a.headroom.as_deref(), Some("4.5"));
    assert!(g.metadata.is_none() && g.iso.is_none() && g.xmp.is_none());
    assert_eq!(g.issues, vec!["metadata-missing"]);
}

#[test]
fn image_without_gain_map() {
    let mut s = Heif::new(b"heic");
    let size = s.prop(ispe(64, 48));
    let cfg = s.prop(hvcc());
    s.item(1, b"hvc1", &[1; 4], &[size, cfg]);
    let img = read(&s.build()).unwrap();
    assert!(img.gain_map.is_none());
    assert_eq!(img.base.location, Location::Item(1));
}

#[test]
fn damaged_files_never_panic() {
    for data in [avif_tmap(0), heic_apple()] {
        for n in 0..data.len() {
            let _ = read(&data[..n]);
        }
        for i in 0..data.len() {
            let mut f = data.clone();
            f[i] ^= 0xFF;
            let _ = read(&f);
        }
    }
    // An ftyp box and nothing else.
    assert!(read(&bx(b"ftyp", b"avif\0\0\0\0avif")).is_err());
}

#[test]
fn primary_version_from_the_base_image_xmp() {
    // avif_tmap, plus an XMP item 4 on the base image (1) with hdrgm:Version.
    let mut s = Heif::new(b"avif");
    s.primary = 3;
    let size = s.prop(ispe(64, 48));
    let small = s.prop(ispe(32, 24));
    let cfg = s.prop(av1c());
    s.item(1, b"av01", &[1; 4], &[size, cfg]);
    s.item(2, b"av01", &[2; 4], &[small, cfg]);
    s.item(3, b"tmap", &tmap_payload(0), &[]);
    s.xmp_item(4, &primary_xmp());
    s.link(b"dimg", 3, &[1, 2]);
    s.link(b"cdsc", 4, &[1]);
    s.group(b"altr", 100, &[3, 1]);
    let g = read(&s.build()).unwrap().gain_map.unwrap();
    assert_eq!(g.primary_version.as_deref(), Some("1.0"));
    assert!(g.issues.is_empty(), "{:?}", g.issues);
}

#[test]
fn tmap_after_the_base_in_altr_keeps_the_gain_map() {
    let g = read(&avif_tmap_custom(&tmap_payload(0), &[1, 3]))
        .unwrap()
        .gain_map
        .unwrap();
    assert_eq!(g.kind, Kind::Iso);
    assert_eq!(g.image.location, Location::Item(2));
    assert!(g.metadata.is_some());
    assert_eq!(g.issues, vec!["tmap-not-preferred"]);
}

#[test]
fn bad_tmap_payload_keeps_the_gain_map() {
    // The version byte, then too few bytes for the ISO payload.
    let g = read(&avif_tmap_custom(&[0, 0, 0], &[3, 1]))
        .unwrap()
        .gain_map
        .unwrap();
    assert!(g.metadata.is_none() && g.iso.is_none());
    assert_eq!(g.image.location, Location::Item(2));
    assert!(g.issues.contains(&"iso-truncated"), "{:?}", g.issues);

    // A payload over the cap is not read at all.
    let g = read(&avif_tmap_custom(&[0; 5000], &[3, 1]))
        .unwrap()
        .gain_map
        .unwrap();
    assert!(g.metadata.is_none() && g.iso.is_none());
    assert_eq!(g.issues, vec!["tmap-too-large", "metadata-missing"]);
}

#[test]
fn gamma_zero_keeps_the_gain_map() {
    // The gamma numerator of the one channel: version 1, header 5, denominators 12, min and max 8.
    let mut payload = tmap_payload(0);
    payload[26..30].fill(0);
    let g = read(&avif_tmap_custom(&payload, &[3, 1]))
        .unwrap()
        .gain_map
        .unwrap();
    assert!(g.iso.is_some() && g.metadata.is_none());
    assert!(g.issues.contains(&"iso-gamma-zero"), "{:?}", g.issues);
}

#[test]
fn multi_extent_xmp_copy_is_charged() {
    // heic_apple with an XMP item of about 64 KiB split in two extents: the copy that
    // `item_bytes` makes must count against `max_alloc` while the XMP is parsed.
    let xmp = format!("{}{}", apple_xmp(), " ".repeat(64 * 1024));
    let mut s = Heif::new(b"heic");
    let size = s.prop(ispe(64, 48));
    let small = s.prop(ispe(32, 24));
    let cfg = s.prop(hvcc());
    let aux = s.prop(auxc(APPLE_AUX));
    s.item(1, b"hvc1", &[1; 4], &[size, cfg]);
    s.item(2, b"hvc1", &[2; 4], &[small, cfg, aux]);
    s.xmp_item(3, &xmp).split(3, 2);
    s.link(b"auxl", 2, &[1]);
    s.link(b"cdsc", 3, &[2]);
    let data = s.build();

    let l = gainmap::Limits {
        max_alloc: xmp.len() * 3 / 2,
        ..limits()
    };
    assert!(matches!(
        gainmap::read(&data, &l, &no_cancel()),
        Err(gainmap::Error::LimitExceeded(gainmap::Limit::Alloc))
    ));
    // With the default budget the same file reads.
    let g = read(&data).unwrap().gain_map.unwrap();
    assert_eq!(g.apple.unwrap().headroom.as_deref(), Some("4.5"));
}

const ADOBE_AUX: &str = "urn:com:photo:aux:hdrgainmap";

/// An AVIF with Adobe's gain map: base 1, gain map 2 (`auxl`, `auxC` Adobe), and the XMP item 3
/// on the gain map when `xmp` is given.
fn avif_adobe(xmp: Option<&str>) -> Vec<u8> {
    let mut s = Heif::new(b"avif");
    let size = s.prop(ispe(64, 48));
    let small = s.prop(ispe(32, 24));
    let cfg = s.prop(av1c());
    let aux = s.prop(auxc(ADOBE_AUX));
    s.item(1, b"av01", &[1; 4], &[size, cfg]);
    s.item(2, b"av01", &[2; 4], &[small, cfg, aux]);
    if let Some(x) = xmp {
        s.xmp_item(3, x);
        s.link(b"cdsc", 3, &[2]);
    }
    s.link(b"auxl", 2, &[1]);
    s.build()
}

#[test]
fn adobe_aux_gain_map_with_hdrgm_xmp_is_ultra_hdr() {
    let img = read(&avif_adobe(Some(&gm_xmp("2", "2.5")))).unwrap();
    assert_eq!(img.container, Container::Avif);
    let g = img.gain_map.unwrap();
    assert_eq!(g.kind, Kind::UltraHdr);
    assert_eq!(g.image.location, Location::Item(2));
    assert_eq!((g.image.width, g.image.height), (32, 24));
    assert!(g.xmp.is_some() && g.apple.is_none() && g.iso.is_none());
    assert_eq!(g.metadata.unwrap().gain_map_max, [2.0; 3]);
    assert!(g.issues.is_empty(), "{:?}", g.issues);
}

#[test]
fn adobe_aux_gain_map_without_xmp_is_kept() {
    let g = read(&avif_adobe(None)).unwrap().gain_map.unwrap();
    assert_eq!(g.kind, Kind::Apple);
    assert_eq!(g.image.location, Location::Item(2));
    assert!(g.metadata.is_none());
    assert_eq!(g.issues, vec!["metadata-missing"]);
}

#[test]
fn an_aux_image_of_another_type_is_not_a_gain_map() {
    let mut s = Heif::new(b"avif");
    let size = s.prop(ispe(64, 48));
    let cfg = s.prop(av1c());
    let aux = s.prop(auxc("urn:example:aux:depth"));
    s.item(1, b"av01", &[1; 4], &[size, cfg]);
    s.item(2, b"av01", &[2; 4], &[size, cfg, aux]);
    s.link(b"auxl", 2, &[1]);
    assert!(read(&s.build()).unwrap().gain_map.is_none());
}

#[test]
fn identity_base_takes_the_codec_of_its_input() {
    let mut s = Heif::new(b"avif");
    s.primary = 3;
    let size = s.prop(ispe(64, 48));
    let cfg = s.prop(av1c());
    s.item(1, b"av01", &[1; 4], &[size, cfg]);
    s.item(3, b"iden", &[], &[size]);
    s.link(b"dimg", 3, &[1]);
    let img = read(&s.build()).unwrap();
    assert_eq!(img.base.codec, Codec::Av1);
    assert_eq!(img.base.location, Location::Item(3));
    assert_eq!(
        (img.base.width, img.base.height, img.base.components),
        (64, 48, 3)
    );
}

#[test]
fn identity_gain_map_takes_the_codec_of_its_input() {
    let mut s = Heif::new(b"avif");
    s.primary = 3;
    let size = s.prop(ispe(64, 48));
    let small = s.prop(ispe(32, 24));
    let cfg = s.prop(av1c());
    s.item(1, b"av01", &[1; 4], &[size, cfg]);
    s.item(2, b"av01", &[2; 4], &[small, cfg]);
    s.item(3, b"tmap", &tmap_payload(0), &[]);
    s.item(4, b"iden", &[], &[small]);
    s.link(b"dimg", 3, &[1, 4]);
    s.link(b"dimg", 4, &[2]);
    s.group(b"altr", 100, &[3, 1]);
    let g = read(&s.build()).unwrap().gain_map.unwrap();
    assert_eq!(g.image.location, Location::Item(4));
    assert_eq!(g.image.codec, Codec::Av1);
    assert_eq!((g.image.width, g.image.height), (32, 24));
    assert!(g.issues.is_empty(), "{:?}", g.issues);
}

/// [`avif_tmap`] with an XMP item on the gain-map image.
fn tmap_with_gain_map_xmp(tmap_version: u8, xml: &str) -> Vec<u8> {
    let mut s = Heif::new(b"avif");
    let size = s.prop(ispe(64, 48));
    let cfg = s.prop(av1c());
    s.item(1, b"av01", &[1; 4], &[size, cfg]);
    s.item(2, b"av01", &[2; 4], &[size, cfg]);
    s.item(3, b"tmap", &tmap_payload(tmap_version), &[]);
    s.xmp_item(4, xml);
    s.link(b"dimg", 3, &[1, 2]);
    s.link(b"cdsc", 4, &[2]);
    s.group(b"altr", 100, &[3, 1]);
    s.build()
}

#[test]
fn tmap_gain_map_xmp_is_read() {
    let apple = read(&tmap_with_gain_map_xmp(0, &apple_xmp()))
        .unwrap()
        .gain_map
        .unwrap();
    assert_eq!(apple.apple.unwrap().headroom.as_deref(), Some("4.5"));
    assert_eq!(apple.kind, Kind::Iso);
    // An unknown tmap version: the hdrgm XMP is the fallback.
    let hdrgm = read(&tmap_with_gain_map_xmp(1, &gm_xmp("2", "2.5")))
        .unwrap()
        .gain_map
        .unwrap();
    assert!(hdrgm.xmp.is_some());
    assert_eq!(hdrgm.metadata.unwrap().gain_map_max, [2.0; 3]);
    assert_eq!(hdrgm.issues, vec!["tmap-version"]);
}
