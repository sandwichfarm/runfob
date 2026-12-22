use super::*;
use std::os::unix::fs::PermissionsExt;

#[test]
fn cues_have_distinct_quiet_envelopes() {
    let low = samples(false);
    assert_ne!(low, samples(true));
    assert_eq!(low.len(), 1920);
    let pcm = low
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b))
        .collect::<Vec<_>>();
    assert_eq!(pcm.first(), Some(&0));
    assert_eq!(pcm.last(), Some(&0));
    assert!(pcm.iter().all(|v| v.unsigned_abs() <= 1800));
    assert!(pcm.iter().any(|v| *v > 1000));
}

#[test]
fn playback_handles_success_rejection_and_hang_without_audio_hardware() {
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("player");
    let player = fake.to_str().unwrap();
    for (body, expected) in [("exit 0", true), ("exit 1", false), ("exec sleep 2", false)] {
        std::fs::write(&fake, format!("#!/bin/sh\ncat >/dev/null\n{body}\n")).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();
        let start = Instant::now();
        let timeout = if body.starts_with("exec") {
            Duration::from_millis(300)
        } else {
            Duration::from_secs(2)
        };
        let result = play(player, &samples(false), timeout);
        assert_eq!(
            result.is_ok(),
            expected,
            "player {body} failed with {result:?}"
        );
        assert!(start.elapsed() < Duration::from_secs(2));
    }
}

#[test]
fn background_player_accepts_multiple_cues_without_disabling_sound() {
    let dir = tempfile::tempdir().unwrap();
    let player = dir.path().join("record");
    let pcm = dir.path().join("record.pcm");
    std::fs::write(&player, "#!/bin/sh\ncat >> \"$0.pcm\"\n").unwrap();
    std::fs::set_permissions(&player, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut sound = Sound::with_player(player.to_str().unwrap());
    let mut expected = Vec::new();
    for high in [false, true] {
        sound.cue(high);
        expected.extend(samples(high));
        let deadline = Instant::now() + Duration::from_secs(3);
        while std::fs::read(&pcm).unwrap_or_default() != expected {
            assert!(!sound.failed(true));
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
    }
    assert!(!sound.failed(true));
}

#[test]
fn failed_player_is_muted_until_reenabled() {
    let mut sound = Sound::with_player("/not-a-real-alsa-player");
    sound.cue(true);
    let deadline = Instant::now() + Duration::from_secs(2);
    while !sound.failed(true) {
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    sound.cue(false);
    assert!(!sound.failed(true));
    assert!(!sound.failed(false));
    assert!(!sound.muted_by_error);
}
