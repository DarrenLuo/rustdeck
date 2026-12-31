use super::*;
use ed25519_dalek::{Signer, SigningKey};
use rand::RngCore;
use std::net::{Ipv6Addr, SocketAddr};

#[test]
fn addr_mangle_decodes_v4_and_v6() {
    // Build an IPv4 mangled address matching hbb_common's formula
    let ip = u32::from_le_bytes([192, 168, 0, 50]) as u128;
    let port = 21118u128;
    let tm = 123_456_789u128;
    let v = ((ip + tm) << 49) | (tm << 17) | (port + (tm & 0xFFFF));
    let mut bytes = v.to_le_bytes().to_vec();
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    let decoded = decode_addr_mangle(&bytes).unwrap();
    assert_eq!(decoded, "192.168.0.50:21118".parse::<SocketAddr>().unwrap());

    // IPv6 18-byte format
    let v6 = Ipv6Addr::LOCALHOST;
    let mut v6_bytes = v6.octets().to_vec();
    v6_bytes.extend_from_slice(&21118u16.to_le_bytes());
    let decoded_v6 = decode_addr_mangle(&v6_bytes).unwrap();
    assert_eq!(decoded_v6, "[::1]:21118".parse::<SocketAddr>().unwrap());
}

#[test]
fn limits_zstd_output_including_the_last_byte() {
    // A single raw block containing "abc".
    let frame = b"\x28\xb5\x2f\xfd\x20\x03\x19\x00\x00abc";
    assert!(looks_like_zstd(frame));
    assert_eq!(decompress_zstd_bounded(frame, 3).unwrap(), b"abc");
    assert!(decompress_zstd_bounded(frame, 2).is_err());
}

#[test]
fn password_hash_matches_two_stage_sha256() {
    let out = hash_peer_password("secret", "salt123", "chal456");
    assert_eq!(out.len(), 32);
    let h1 = Sha256::digest(b"secretsalt123");
    let mut h2_in = h1.to_vec();
    h2_in.extend_from_slice(b"chal456");
    let expected = Sha256::digest(&h2_in);
    assert_eq!(out, expected.as_slice());
}

#[test]
fn verifies_attached_ed25519_id_pk() {
    let mut seed = [0u8; 32];
    rand::rng().fill_bytes(&mut seed);
    let sk = SigningKey::from_bytes(&seed);
    let vk = sk.verifying_key();

    let peer_pk = [0x42u8; 32];
    let id_pk_proto = [&b"\x0a\x09123456789\x12\x20"[..], &peer_pk, b"\x20\x01"].concat();

    let sig = sk.sign(&id_pk_proto);
    let mut signed = Vec::with_capacity(64 + id_pk_proto.len());
    signed.extend_from_slice(&sig.to_bytes());
    signed.extend_from_slice(&id_pk_proto);

    let parsed = verify_and_decode_id_pk(&signed, &vk).unwrap();
    assert_eq!(parsed.id, "123456789");
    assert_eq!(parsed.pk, peer_pk);
    assert_eq!(parsed.kx_version, 1);

    // Tampering must fail verification
    signed[70] ^= 0x01;
    assert!(verify_and_decode_id_pk(&signed, &vk).is_err());

    for invalid in [&[0x0a, 1][..], &[0x12, 1, 1]] {
        let signed = [sk.sign(invalid).to_bytes().as_slice(), invalid].concat();
        assert!(verify_and_decode_id_pk(&signed, &vk).is_err());
    }
}

#[test]
fn decodes_video_frame_and_filters_empty_packets() {
    // VP9 on display 1, one empty frame followed by a key frame.
    let msg = [
        0x32, 19, 0x32, 15, 10, 0, 10, 11, 10, 4, 0x82, 0x49, 0x83, 0x42, 16, 1, 24, 0xb9, 0x60,
        0x70, 1,
    ];
    match decode_peer_message(&msg).unwrap() {
        PeerMessage::VideoFrame {
            display,
            codec,
            frames,
        } => {
            assert_eq!(display, 1);
            assert_eq!(codec, VideoCodec::Vp9);
            assert_eq!(frames.len(), 1);
            assert!(frames[0].key);
            assert_eq!(frames[0].pts, 12345);
            assert_eq!(frames[0].data, b"\x82\x49\x83\x42");
        }
        other => panic!("unexpected: {other:?}"),
    }
}

#[test]
fn decodes_login_display_defaults_and_explicit_scale() {
    // LoginResponse with two displays and both feature bits.
    let msg = [
        0x42, 25, 0x12, 23, 0x22, 0, 0x22, 13, 8, 1, 0x30, 0, 0x49, 0, 0, 0, 0, 0, 0, 0xf8, 0x3f,
        0x4a, 4, 8, 1, 16, 1,
    ];
    let PeerMessage::LoginResponse(PeerLoginOutcome::PeerInfo(info)) =
        decode_peer_message(&msg).unwrap()
    else {
        panic!("expected login response");
    };
    assert!(info.privacy_mode_supported && info.terminal_supported);
    assert!(info.displays[0].online);
    assert_eq!(info.displays[0].scale, 1.0);
    assert_eq!(info.displays[1].x, -1);
    assert!(!info.displays[1].online);
    assert_eq!(info.displays[1].scale, 1.5);
}

#[test]
fn signed_coordinates_and_repeated_input_fields_match_peer_bytes() {
    for v in [-1920, -1, 0, 1, 1080, -32768, 32767] {
        let msg = Payload::CursorPosition(input::CursorPosition { x: v, y: -v }).into_frame();
        assert!(
            matches!(decode_peer_message(&msg), Ok(PeerMessage::CursorPosition {x, y}) if x == v && y == -v)
        );
    }
    assert_eq!(
        encode_mouse_event(1, -1920, 1, &[2, 3]),
        [0x52, 11, 8, 1, 16, 0xff, 0x1d, 24, 2, 32, 2, 32, 3]
    );
    let key = PeerKeyEvent {
        down: true,
        press: false,
        union: PeerKeyUnion::ControlKey(0),
        modifiers: vec![2, 3],
        mode: 1,
    };
    assert_eq!(
        encode_key_event(&key),
        [0x7a, 10, 8, 1, 24, 0, 64, 2, 64, 3, 72, 1]
    );
    assert_eq!(
        encode_misc_capture_displays_set(0),
        [0x9a, 1, 6, 0xf2, 1, 3, 0x1a, 1, 0]
    );
}

#[test]
fn decodes_audio_format_and_audio_frame() {
    assert!(matches!(
        decode_peer_message(&[0x9a, 1, 2, 0x42, 0]),
        Ok(PeerMessage::Misc(PeerMisc::AudioFormat {
            sample_rate: 48_000,
            channels: 2
        }))
    ));
    let msg = [0x9a, 1, 8, 0x42, 6, 8, 0x80, 0xf7, 2, 16, 2];
    match decode_peer_message(&msg).unwrap() {
        PeerMessage::Misc(PeerMisc::AudioFormat {
            sample_rate,
            channels,
        }) => {
            assert_eq!(sample_rate, 48_000);
            assert_eq!(channels, 2);
        }
        other => panic!("unexpected: {other:?}"),
    }

    let audio_msg = [0x5a, 6, 10, 4, 0xfc, 1, 2, 3];
    match decode_peer_message(&audio_msg).unwrap() {
        PeerMessage::AudioFrame(data) => assert_eq!(data, b"\xFC\x01\x02\x03"),
        other => panic!("unexpected: {other:?}"),
    }
}

#[test]
fn round_trips_file_response_block_done_and_dir() {
    let block_msg = encode_file_response_block(42, 3, b"hello world", true, 7);
    match decode_peer_message(&block_msg).unwrap() {
        PeerMessage::FileResponse(PeerFileResponse::Block {
            id,
            file_num,
            data,
            compressed,
            blk_id,
        }) => {
            assert_eq!(id, 42);
            assert_eq!(file_num, 3);
            assert_eq!(data, b"hello world");
            assert!(compressed);
            assert_eq!(blk_id, 7);
        }
        other => panic!("unexpected: {other:?}"),
    }

    let done_msg = encode_file_response_done(42, -1);
    match decode_peer_message(&done_msg).unwrap() {
        PeerMessage::FileResponse(PeerFileResponse::Done { id, file_num }) => {
            assert_eq!(id, 42);
            assert_eq!(file_num, -1);
        }
        other => panic!("unexpected: {other:?}"),
    }

    // Verify FileResponse::Dir decoding
    let entry = FileEntryInfo {
        entry_type: 4,
        name: "report.pdf".to_string(),
        is_hidden: false,
        size: 1024,
        modified_time: 1_700_000_000,
    };
    let msg = b"\x92\x01\x2a\x0a\x28\x08\x01\x12\x0b/home/alice\x1a\x17\x08\x04\x12\x0areport.pdf\x20\x80\x08\x28\x80\xe2\xcf\xaa\x06";
    match decode_peer_message(msg).unwrap() {
        PeerMessage::FileResponse(PeerFileResponse::Dir { id, path, entries }) => {
            assert_eq!(id, 1);
            assert_eq!(path, "/home/alice");
            assert_eq!(entries, vec![entry]);
        }
        other => panic!("unexpected: {other:?}"),
    }
}

#[test]
fn send_confirm_preserves_zero_offset_and_signed_file_number() {
    assert_eq!(
        encode_file_send_confirm(0, -1, false, 0),
        [0x8a, 1, 6, 0x4a, 4, 16, 1, 32, 0]
    );
    assert_eq!(
        encode_file_send_confirm(0, 0, true, 5),
        [0x8a, 1, 4, 0x4a, 2, 24, 1]
    );
}

#[test]
fn encodes_toggle_privacy_mode_and_empty_login_modes() {
    assert_eq!(
        encode_misc_toggle_privacy_mode(true, ""),
        [0x9a, 1, 5, 0x8a, 2, 2, 16, 1]
    );
    let mut request = PeerLoginRequest {
        username: String::new(),
        password: vec![],
        my_id: String::new(),
        my_name: String::new(),
        my_platform: String::new(),
        version: String::new(),
        session_id: 42,
        option: OptionConfig {
            custom_fps: -1,
            ..Default::default()
        },
        file_transfer: Some(FileTransferInit::default()),
        terminal: Some(String::new()),
    };
    assert_eq!(encode_login_request(&request), [0x3a, 4, 0x3a, 0, 0x50, 42]);
    request.file_transfer = None;
    assert_eq!(
        encode_login_request(&request),
        [0x3a, 5, 0x82, 1, 0, 0x50, 42]
    );
    request.terminal = None;
    request.option.supported_decoding = Some(SupportedDecoding::default());
    assert_eq!(
        encode_login_request(&request),
        [0x3a, 6, 0x32, 2, 0x52, 0, 0x50, 42]
    );
}

#[test]
fn round_trips_terminal_messages_and_clipboard_png() {
    let login = encode_login_request(&PeerLoginRequest {
        username: "123456789".to_string(),
        password: vec![9, 8, 7],
        my_id: "rustdeck-term".to_string(),
        my_name: "Ops".to_string(),
        my_platform: "Web".to_string(),
        version: "1.4.0".to_string(),
        session_id: 42,
        option: OptionConfig::default(),
        file_transfer: None,
        terminal: Some(String::new()),
    });
    assert!(!login.is_empty());
    assert_eq!(
        encode_terminal_open(0, 24, 80),
        [0xfa, 1, 6, 10, 4, 16, 24, 24, 80]
    );
    assert_eq!(
        encode_terminal_data(0, b"ls"),
        [0xfa, 1, 6, 18, 4, 18, 2, b'l', b's']
    );
    assert_eq!(
        encode_terminal_resize(0, 40, 120),
        [0xfa, 1, 6, 26, 4, 16, 40, 24, 120]
    );
    assert_eq!(encode_terminal_close(0), [0xfa, 1, 2, 34, 0]);

    // Persistent session IDs may occur in both unpacked and packed form.
    let msg = [
        0x82, 2, 22, 10, 20, 8, 0, 16, 1, 26, 2, b'o', b'k', 32, 0xe1, 0x21, 48, 1, 50, 3, 2, 0x80,
        1, 56, 1,
    ];
    match decode_peer_message(&msg).unwrap() {
        PeerMessage::TerminalResponse(PeerTerminalResponse::Opened {
            terminal_id,
            success,
            pid,
            persistent_sessions,
            replay_terminal_output,
            ..
        }) => {
            assert_eq!(terminal_id, 0);
            assert!(success);
            assert_eq!(pid, 4321);
            assert_eq!(persistent_sessions, [1, 2, 128]);
            assert!(replay_terminal_output);
        }
        other => panic!("unexpected terminal response: {other:?}"),
    }

    let png_bytes = b"\x89PNG\r\n\x1a\nfake";
    let cb_msg = encode_clipboard_image_png(png_bytes);
    match decode_peer_message(&cb_msg).unwrap() {
        PeerMessage::Clipboard(cb) => {
            assert_eq!(cb.format, CLIPBOARD_FORMAT_IMAGE_PNG);
            assert_eq!(cb.content, png_bytes);
        }
        other => panic!("unexpected clipboard response: {other:?}"),
    }
}

#[test]
fn distinguishes_unknown_messages_from_corrupt_frames() {
    assert!(matches!(
        decode_peer_message(&[0xfa, 7, 0]),
        Ok(PeerMessage::Ignored)
    ));
    assert!(decode_peer_message(&[0x42, 2, 0x12, 2]).is_err());
    assert!(decode_peer_message(&[0x4a, 3, 10, 1, 0xff]).is_err());
    assert!(decode_peer_message(&[0x70, 0, 0xff]).is_err());
    assert_eq!(encode_clipboard_text(""), [0x82, 1, 2, 18, 0]);
    assert_eq!(encode_public_key_msg(&[], &[], 0), [0x22, 0]);
}
