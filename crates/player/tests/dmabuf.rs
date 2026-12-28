//! dma-buf frame producer smoke test: needs a DRM render node with EGL/GBM, skips otherwise.
#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use player::dmabuf::{Frame, FrameProducer};
use player::{Backend, LoadRequest, Player, PlayerConfig};

fn wait_frame(producer: &FrameProducer, mut accept: impl FnMut(&Frame) -> bool) -> Frame {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(frame) = producer.latest()
            && accept(&frame)
        {
            return frame;
        }
        assert!(Instant::now() < deadline, "timed out waiting for a frame");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn produces_frames_and_resizes() {
    let cfg = PlayerConfig {
        extra_options: vec![("ao".into(), "null".into())],
        allow_generated_sources: true,
        ..PlayerConfig::default()
    };
    let (player, _events) = Player::new(cfg, Backend::Embedded).unwrap();
    let producer = match FrameProducer::builder(&player).size(320, 240).build() {
        Ok(p) => p,
        Err(err) => {
            eprintln!("skipped: {err}");
            return;
        }
    };
    player
        .load(&LoadRequest { url: "av://lavfi:testsrc2=size=640x360:rate=30".into(), ..LoadRequest::default() })
        .unwrap();

    let first = wait_frame(&producer, |f| f.sequence() > 2);
    assert_eq!((first.width(), first.height()), (320, 240));
    assert!(first.stride() >= 320 * 4);
    assert_eq!(first.fourcc(), u32::from_le_bytes(*b"AB24"));

    producer.set_size(200, 100);
    let resized = wait_frame(&producer, |f| f.width() == 200);
    assert_eq!(resized.height(), 100);
    assert!(resized.sequence() > first.sequence());
}
