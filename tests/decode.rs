//! `decode` of a synthetic base image and gain map: sizes, channels, the serial result for every
//! `max_threads`, errors, and the HEIF placeholder.

mod common;

use common::*;
use gainmap::{Error, GainMapImage, Limit, Limits};

fn file(gm: &[u8]) -> (Vec<u8>, GainMapImage) {
    let primary = vec![app1_xmp(&primary_xmp())];
    let b = with_mpf(&primary, &jpeg_rgb(16, 16), gm, true);
    let img = gainmap::read(&b.file, &limits(), &no_cancel()).unwrap();
    (b.file, img)
}

#[test]
fn base_rgba_and_gray_gain_map() {
    let gm = with_segments(&jpeg_gray(8, 8), &[app1_xmp(&gm_xmp("2", "2.5"))]);
    let (data, img) = file(&gm);
    let d = gainmap::decode(&data, &img, &limits(), &no_cancel()).unwrap();
    let b = d.base.as_pixels().unwrap();
    assert_eq!((b.width, b.height, b.channels), (16, 16, 4));
    assert_eq!(b.data.len(), 16 * 16 * 4);
    assert!(b.data.chunks(4).all(|p| p[3] == 255));
    let g = d.gain_map.unwrap();
    let g = g.as_pixels().unwrap();
    assert_eq!((g.width, g.height, g.channels), (8, 8, 1));
    assert_eq!(g.data.len(), 8 * 8);
}

#[test]
fn rgb_gain_map_is_rgba() {
    let gm = with_segments(&jpeg_rgb(8, 8), &[app1_xmp(&gm_xmp("2", "2.5"))]);
    let (data, img) = file(&gm);
    assert_eq!(img.gain_map.as_ref().unwrap().image.components, 3);
    let d = gainmap::decode(&data, &img, &limits(), &no_cancel()).unwrap();
    let g = d.gain_map.unwrap();
    let g = g.as_pixels().unwrap();
    assert_eq!((g.width, g.height, g.channels), (8, 8, 4));
    assert_eq!(g.data.len(), 8 * 8 * 4);
}

#[test]
fn image_without_gain_map() {
    let data = jpeg_rgb(16, 16);
    let img = gainmap::read(&data, &limits(), &no_cancel()).unwrap();
    let d = gainmap::decode(&data, &img, &limits(), &no_cancel()).unwrap();
    assert_eq!((d.base.width(), d.base.height()), (16, 16));
    assert!(d.gain_map.is_none());
}

#[test]
fn the_result_does_not_depend_on_max_threads() {
    let gm = with_segments(&jpeg_gray(8, 8), &[app1_xmp(&gm_xmp("2", "2.5"))]);
    let (data, img) = file(&gm);
    let one = Limits {
        max_threads: 1,
        ..limits()
    };
    let want = gainmap::decode(&data, &img, &one, &no_cancel()).unwrap();
    for t in [2, 4, Limits::default().max_threads] {
        let l = Limits {
            max_threads: t,
            ..limits()
        };
        assert_eq!(
            gainmap::decode(&data, &img, &l, &no_cancel()).unwrap(),
            want
        );
    }
}

#[test]
fn decoded_pixels_match_the_jpeg_decoder() {
    // The base of `decode` is what `jpeg::decode` gives for the same bytes, tightly packed.
    let gm = with_segments(&jpeg_gray(8, 8), &[app1_xmp(&gm_xmp("2", "2.5"))]);
    let (data, img) = file(&gm);
    let bytes = img
        .coded_bytes(&data, &img.base, &limits(), &no_cancel())
        .unwrap();
    let o = jpeg::DecodeOptions {
        format: jpeg::Format::Rgba,
        ..jpeg::DecodeOptions::default()
    };
    let want = jpeg::decode(&bytes, &o, &jpeg::Limits::default(), &no_cancel()).unwrap();
    let jpeg::Image::Rgba(rgba) = want.image else {
        panic!("not rgba");
    };
    let d = gainmap::decode(&data, &img, &limits(), &no_cancel()).unwrap();
    let base = d.base.as_pixels().unwrap();
    for y in 0..16 {
        let at = y * rgba.stride;
        assert_eq!(
            base.data[y * 64..(y + 1) * 64],
            rgba.pix[at..at + 64],
            "row {y}"
        );
    }
}

#[test]
fn limits_and_cancel() {
    let gm = with_segments(&jpeg_gray(8, 8), &[app1_xmp(&gm_xmp("2", "2.5"))]);
    let (data, img) = file(&gm);
    let tiny = Limits {
        max_pixels: 10,
        ..limits()
    };
    assert_eq!(
        gainmap::decode(&data, &img, &tiny, &no_cancel()),
        Err(Error::LimitExceeded(Limit::Pixels))
    );
    let tiny = Limits {
        max_alloc: 1024,
        ..limits()
    };
    assert_eq!(
        gainmap::decode(&data, &img, &tiny, &no_cancel()),
        Err(Error::LimitExceeded(Limit::Alloc))
    );
    let cancel = std::sync::atomic::AtomicBool::new(true);
    assert_eq!(
        gainmap::decode(&data, &img, &limits(), &cancel),
        Err(Error::Cancelled)
    );
}

#[test]
fn wrong_data_is_an_error_not_a_panic() {
    let gm = with_segments(&jpeg_gray(8, 8), &[app1_xmp(&gm_xmp("2", "2.5"))]);
    let (data, img) = file(&gm);
    // The input is shorter than the ranges.
    assert_eq!(
        gainmap::decode(&data[..100], &img, &limits(), &no_cancel()),
        Err(Error::Truncated)
    );
    // Same size, but the bytes are not JPEG.
    let zeros = vec![0u8; data.len()];
    assert!(gainmap::decode(&zeros, &img, &limits(), &no_cancel()).is_err());
}

// The HEIF and AVIF files of tests/common have items that are not valid HEVC or AV1 streams: the
// decode reaches the codec, which refuses them. Pixel parity with libheif and libavif is the job
// of tests/parity (docs/parity.md).
#[test]
fn heif_items_that_are_not_streams_are_codec_errors() {
    let data = avif_tmap(0);
    let img = gainmap::read(&data, &limits(), &no_cancel()).unwrap();
    let r = gainmap::decode(&data, &img, &limits(), &no_cancel());
    #[cfg(feature = "avif")]
    assert_eq!(r.map(|_| ()).unwrap_err().class(), "av1");
    #[cfg(not(feature = "avif"))]
    assert_eq!(r, Err(Error::Unsupported("av1 decode")));

    let data = heic_apple();
    let img = gainmap::read(&data, &limits(), &no_cancel()).unwrap();
    let r = gainmap::decode(&data, &img, &limits(), &no_cancel());
    #[cfg(feature = "heif")]
    assert_eq!(r.map(|_| ()).unwrap_err().class(), "hevc");
    #[cfg(not(feature = "heif"))]
    assert_eq!(r, Err(Error::Unsupported("hevc decode")));
}

#[test]
fn heif_decode_checks_cancel_first() {
    for data in [avif_tmap(0), heic_apple()] {
        let img = gainmap::read(&data, &limits(), &no_cancel()).unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(true);
        assert_eq!(
            gainmap::decode(&data, &img, &limits(), &cancel),
            Err(Error::Cancelled)
        );
    }
}

#[test]
fn damaged_heif_files_never_panic_in_decode() {
    for data in [avif_tmap(0), heic_apple()] {
        let one = Limits {
            max_threads: 1,
            ..limits()
        };
        for n in 0..data.len() {
            if let Ok(img) = gainmap::read(&data[..n], &one, &no_cancel()) {
                let _ = gainmap::decode(&data[..n], &img, &one, &no_cancel());
            }
        }
        for i in 0..data.len() {
            let mut f = data.clone();
            f[i] ^= 0xFF;
            if let Ok(img) = gainmap::read(&f, &limits(), &no_cancel()) {
                let _ = gainmap::decode(&f, &img, &limits(), &no_cancel());
            }
        }
    }
}

// A grid base whose second tile is linked by more `tmap` items than `max_images`: `read` checks
// only the first tile, so `decode` has to count every tile before the codec calls `Heif::image`.
#[cfg(feature = "avif")]
#[test]
fn grid_tiles_are_counted_before_the_codec_runs() {
    let mut s = Heif::new(b"avif");
    s.primary = 5;
    let size = s.prop(ispe(128, 48));
    let tile = s.prop(ispe(64, 48));
    let cfg = s.prop(av1c());
    s.item(1, b"av01", &[1; 4], &[tile, cfg]);
    s.item(2, b"av01", &[2; 4], &[tile, cfg]);
    s.item(5, b"grid", &[0, 0, 0, 1, 0, 128, 0, 48], &[size]);
    s.link(b"dimg", 5, &[1, 2]);
    for k in 0..3 {
        s.item(10 + k, b"tmap", &tmap_payload(0), &[]);
        s.link(b"dimg", 10 + k, &[2]);
    }
    let data = s.build();
    let l = Limits {
        max_images: 2,
        ..limits()
    };
    let img = gainmap::read(&data, &l, &no_cancel()).unwrap();
    assert_eq!(
        gainmap::decode(&data, &img, &l, &no_cancel()).map(|_| ()),
        Err(Error::LimitExceeded(Limit::Images))
    );
}

// One tile id repeated across a wide grid is counted once, in one pass, and still fails when
// more `tmap` items than `max_images` link it.
#[cfg(feature = "avif")]
#[test]
fn repeated_grid_tile_is_counted() {
    let mut s = Heif::new(b"avif");
    s.primary = 5;
    let size = s.prop(ispe(12800, 48));
    let tile = s.prop(ispe(64, 48));
    let cfg = s.prop(av1c());
    s.item(1, b"av01", &[1; 4], &[tile, cfg]);
    s.item(5, b"grid", &[0, 0, 0, 199, 0x32, 0, 0, 48], &[size]);
    s.link(b"dimg", 5, &[1; 200]);
    for k in 0..3 {
        s.item(10 + k, b"tmap", &tmap_payload(0), &[]);
        s.link(b"dimg", 10 + k, &[1]);
    }
    let data = s.build();
    let l = Limits {
        max_images: 2,
        ..limits()
    };
    let img = gainmap::read(&data, &l, &no_cancel());
    // `read` may already refuse the base (it counts the first tile); either way it is `Images`.
    let r = img.and_then(|i| gainmap::decode(&data, &i, &l, &no_cancel()).map(|_| ()));
    assert_eq!(r, Err(Error::LimitExceeded(Limit::Images)));
}

// An `iden` base reaches the codec as its input: hevc refuses an `iden` item itself.
#[cfg(feature = "heif")]
#[test]
fn heic_iden_base_is_decoded_as_its_input() {
    let mut s = Heif::new(b"heic");
    s.primary = 3;
    let size = s.prop(ispe(64, 48));
    let cfg = s.prop(hvcc());
    s.item(1, b"hvc1", &[1; 4], &[size, cfg]);
    s.item(3, b"iden", &[], &[size]);
    s.link(b"dimg", 3, &[1]);
    let data = s.build();
    let img = gainmap::read(&data, &limits(), &no_cancel()).unwrap();
    let e = gainmap::decode(&data, &img, &limits(), &no_cancel())
        .map(|_| ())
        .unwrap_err();
    assert_eq!(e.class(), "hevc");
    assert!(!format!("{e:?}").contains("not HEVC"), "{e:?}");
}

#[cfg(feature = "avif")]
#[derive(Default)]
struct Bits(Vec<u8>, usize);

#[cfg(feature = "avif")]
impl Bits {
    fn put(&mut self, n: u32, v: u64) {
        for i in (0..n).rev() {
            if self.1.is_multiple_of(8) {
                self.0.push(0);
            }
            *self.0.last_mut().unwrap() |= (((v >> i) & 1) as u8) << (7 - self.1 % 8);
            self.1 += 1;
        }
    }
}

/// One AV1 temporal unit, 16 x 16, two spatial layers with one key frame each: operating point 0
/// is both layers (the output is layer 1), operating point 1 is layer 0 only.
#[cfg(feature = "avif")]
fn two_layers() -> Vec<u8> {
    let mut s = Bits::default();
    for (n, v) in [
        (3, 0), // profile
        (1, 0), // still picture
        (1, 0), // reduced header
        (1, 0), // timing info
        (1, 0), // display delay
        (5, 1), // two operating points
        (12, 0x301),
        (5, 4),
        (12, 0x101),
        (5, 4),
        (4, 3), // 16 x 16
        (4, 3),
        (4, 15),
        (4, 15),
        (4, 0), // frame ids, sb128, filter intra, intra edge
        (4, 0), // inter tools
        (1, 0), // order hint
        (1, 0), // screen content choose, force
        (1, 0),
        (3, 0), // superres, cdef, restoration
        (6, 0), // 8-bit 4:2:0
        (1, 0), // film grain
        (1, 1), // trailing bit
    ] {
        s.put(n, v);
    }
    let frame = |layer: u8, tile: &[u8]| {
        let mut f = Bits::default();
        for (n, v) in [
            (1, 0), // show_existing_frame
            (2, 0), // KEY_FRAME
            (1, 1), // show_frame
            (3, 0), // cdf update, size override, render size
            (1, 1), // end update
            (1, 1), // tiles
            (8, 100),
            (6, 0), // quantizer deltas, segmentation, delta q
            (12, 0),
            (5, 0), // loop filter, tx mode, tx set
            (1, 0),
        ] {
            f.put(n, v);
        }
        f.0.extend_from_slice(tile);
        let mut o = vec![(6 << 3) | 4 | 2, layer << 3, f.0.len() as u8];
        o.extend(f.0);
        o
    };
    let mut v = vec![2 << 3 | 2, 0, 1 << 3 | 2, s.0.len() as u8];
    v.extend(s.0);
    v.extend(frame(0, &[1, 2, 3, 4]));
    v.extend(frame(1, &[0x55; 16]));
    v
}

/// The luma of an `av01` item of [`two_layers`] with the property `extra`.
#[cfg(feature = "avif")]
fn layered_luma(extra: Option<Vec<u8>>) -> Result<Vec<u8>, Error> {
    let mut s = Heif::new(b"avif");
    let size = s.prop(ispe(16, 16));
    let cfg = s.prop(bx(b"av1C", &[0x81, 0, 0x0c, 0]));
    let mut a = vec![size, cfg];
    a.extend(extra.map(|p| s.prop(p)));
    s.item(1, b"av01", &two_layers(), &a);
    let data = s.build();
    let img = gainmap::read(&data, &limits(), &no_cancel()).unwrap();
    let d = gainmap::decode(&data, &img, &limits(), &no_cancel())?;
    let gainmap::Picture::Planes(p) = d.base else {
        panic!("not planes")
    };
    let gainmap::Samples::U8(v) = &p.planes[0].samples else {
        panic!("not 8-bit")
    };
    Ok(v.clone())
}

#[cfg(feature = "avif")]
#[test]
fn a1op_and_lsel_of_an_av1_item_are_honoured() {
    let a1op = |op| Some(bx(b"a1op", &[op]));
    let lsel = |id: u16| Some(bx(b"lsel", &id.to_be_bytes()));
    let layer1 = layered_luma(None).unwrap();
    let layer0 = layered_luma(a1op(1)).unwrap();
    assert_ne!(layer0, layer1);
    assert_eq!(layered_luma(a1op(0)).unwrap(), layer1);
    assert_eq!(layered_luma(lsel(1)).unwrap(), layer1);
    assert_eq!(layered_luma(lsel(0xFFFF)).unwrap(), layer1);
    assert_eq!(layered_luma(lsel(0)).unwrap(), layer0);
    // A layer that the item does not have.
    assert_eq!(layered_luma(lsel(3)).unwrap_err().class(), "av1");
}

/// Each tile of a grid decodes its own operating point and layer.
#[cfg(feature = "avif")]
#[test]
fn a1op_and_lsel_of_grid_tiles() {
    let grid = |first: Option<Vec<u8>>, second: Option<Vec<u8>>| {
        let mut s = Heif::new(b"avif");
        s.primary = 5;
        let size = s.prop(ispe(32, 16));
        let tile = s.prop(ispe(16, 16));
        let cfg = s.prop(bx(b"av1C", &[0x81, 0, 0x0c, 0]));
        for (id, extra) in [(1, first), (2, second)] {
            let mut a = vec![tile, cfg];
            a.extend(extra.map(|p| s.prop(p)));
            s.item(id, b"av01", &two_layers(), &a);
        }
        s.item(5, b"grid", &[0, 0, 0, 1, 0, 32, 0, 16], &[size]);
        s.link(b"dimg", 5, &[1, 2]);
        let data = s.build();
        let img = gainmap::read(&data, &limits(), &no_cancel()).unwrap();
        let d = gainmap::decode(&data, &img, &limits(), &no_cancel()).unwrap();
        let gainmap::Picture::Planes(p) = d.base else {
            panic!("not planes")
        };
        let gainmap::Samples::U8(v) = &p.planes[0].samples else {
            panic!("not 8-bit")
        };
        let half =
            |x: usize| -> Vec<u8> { v.chunks(32).flat_map(|r| &r[x..x + 16]).copied().collect() };
        (half(0), half(16))
    };
    let a1op = |op| Some(bx(b"a1op", &[op]));
    let lsel = |id: u16| Some(bx(b"lsel", &id.to_be_bytes()));
    let layer1 = layered_luma(None).unwrap();
    let layer0 = layered_luma(a1op(1)).unwrap();
    assert_eq!(grid(a1op(1), None), (layer0.clone(), layer1.clone()));
    assert_eq!(grid(None, lsel(0)), (layer1.clone(), layer0));
    assert_eq!(grid(a1op(0), lsel(0xFFFF)), (layer1.clone(), layer1));
}
