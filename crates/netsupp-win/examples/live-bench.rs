use std::time::Instant;

fn main() {
    let mut encoder = None;
    let mut decoder = netsupp_win::screen_codec::VideoDecoder::new();
    let mut encode_time = std::time::Duration::ZERO;
    let mut decode_time = std::time::Duration::ZERO;
    let mut total = 0usize;
    for i in 0..30 {
        let frame = netsupp_win::screen::grab_fit(1280, 720).expect("screen");
        if encoder.is_none() {
            encoder = Some(
                netsupp_win::screen_codec::VideoEncoder::new(
                    frame.width as usize,
                    frame.height as usize,
                )
                .expect("encoder"),
            );
            println!("picture {}x{}", frame.width, frame.height);
        }
        let at = Instant::now();
        let data = encoder
            .as_mut()
            .unwrap()
            .encode(frame.width as usize, frame.height as usize, &frame.rgb)
            .expect("encode");
        encode_time += at.elapsed();
        total += data.len();
        if i == 0 || i == 9 || i == 29 {
            println!(
                "frame {i}: {} bytes keyframe={}",
                data.len(),
                netsupp_win::screen_codec::is_keyframe(&data)
            );
        }
        let at = Instant::now();
        let _ = decoder.decode(&data).expect("decoded");
        decode_time += at.elapsed();
    }
    println!(
        "encode {:?}/frame, decode {:?}/frame, {} bytes total",
        encode_time / 30,
        decode_time / 30,
        total
    );
}
