use super::*;
use crate::renderer::Tier;

#[test]
fn portraits_world_and_scenery_share_only_identical_levels() {
    let mut r = Renderer::headless_lightweight().unwrap();
    assert_eq!(skin_side(&r), None);
    limit_scenery(&mut r, Some(8));
    limit_skins(&mut r, Some(32));
    let img = image::RgbaImage::from_pixel(128, 64, image::Rgba([120, 60, 210, 255]));
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let materials = [gw_assets::Material {
        base: Some(0),
        ..Default::default()
    }];
    for bytes in [
        png.into_inner(),
        dds::cook(&img, dds::Usage::Colour).unwrap(),
    ] {
        let textures = vec![gw_assets::Texture {
            bytes,
            wrap: [Wrap::Repeat; 2],
        }];
        let prepare = || Images::prepare(textures.clone(), Tier::Lightweight, &materials);
        let staged = prepare();
        let scenery = load(&r, &materials, &textures).unwrap();
        let world = load_skin(&r, &materials, &textures).unwrap();
        let another = staged.upload(&r, &materials).unwrap();
        let preview = with_skin_side(&r, None, || {
            let nested =
                with_skin_side(&r, Some(8), || load_skin(&r, &materials, &textures)).unwrap();
            assert!(Arc::ptr_eq(&scenery[0]._tiles[0], &nested[0]._tiles[0]));
            assert_eq!(skin_side(&r), None);
            prepare().upload(&r, &materials).unwrap()
        });
        assert_eq!(scenery_side(&r), Some(8));
        assert_eq!(skin_side(&r), Some(32));
        assert_eq!(scenery[0]._tiles[0].size(), [8, 4]);
        assert_eq!(world[0]._tiles[0].size(), [32, 16]);
        assert_eq!(preview[0]._tiles[0].size(), [128, 64]);
        assert!(Arc::ptr_eq(&world[0]._tiles[0], &another[0]._tiles[0]));
        assert_eq!(tile_stats(&r).resident, 3);
        eprintln!(
            "scenery/world/portrait payloads {:?} bytes",
            [&scenery, &world, &preview].map(|s| s[0]._tiles[0].bytes())
        );
    }
    assert_eq!(resident_tile_bytes(&r), 0);
    assert_eq!(tile_stats(&r).uploads, 6);
    let err: Result<()> = with_skin_side(&r, None, || anyhow::bail!("preview cancelled"));
    assert!(err.is_err());
    assert_eq!(skin_side(&r), Some(32));
    limit_skins(&mut r, Some(0));
    assert_eq!(skin_side(&r), None);
}
