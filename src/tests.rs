use crate::{api, media::*, model::*, render::*, store::*};
use anyhow::Result;
use serde_json::json;
use std::fs;
use tempfile::tempdir;
#[test]
fn batch_history_and_stale_writes() -> Result<()> {
    let dir = tempdir()?;
    let s = Store::new(dir.path().join("Trip.ado"))?;
    s.create()?;
    let ops:Vec<_>=(0..150).map(|n|json!({"op":"place","value":{"id":format!("t{n}"),"track":"T1","text":"intro","start":n*60,"len":60}})).collect();
    assert_eq!(s.change(0, "validate", &ops)?.end(), 9000);
    assert_eq!(s.read()?.revision, 0);
    assert_eq!(s.change(0, "apply", &ops)?.clips.len(), 150);
    assert!(s.change(0, "apply", &ops).is_err());
    let bad = [
        json!({"op":"delete","id":"t1"}),
        json!({"op":"move","id":"missing","start":4}),
    ];
    assert!(format!("{:#}", s.change(1, "apply", &bad).unwrap_err()).contains("operation 1"));
    assert_eq!(s.read()?.clips.len(), 150);
    assert_eq!(s.change(1, "undo", &[])?.clips.len(), 0);
    assert_eq!(s.change(2, "redo", &[])?.clips.len(), 150);
    assert_eq!(s.change(3, "restore", &[json!(0)])?.clips.len(), 0);
    Ok(())
}
#[test]
fn insert_overwrite_keys_and_lock() -> Result<()> {
    let p=Project::default().apply(&[json!({"op":"place","value":{"id":"base","track":"T1","len":120,"keys":{"x":[{"frame":0,"value":0},{"frame":100,"value":1}]}}})])?;
    let q = p.apply(&[json!({"op":"insert","value":{"track":"T1","start":30,"len":10}})])?;
    assert_eq!(q.end(), 130);
    assert_eq!(q.clips[1].at("x", 0., 0.), 0.3);
    let r = p.apply(&[json!({"op":"overwrite","value":{"track":"T1","start":30,"len":10}})])?;
    assert_eq!(r.end(), 120);
    assert_eq!(r.clips[1].at("x", 0., 0.), 0.4);
    assert!(
        p.apply(&[
            json!({"op":"track","id":"T1","value":{"locked":true}}),
            json!({"op":"delete","id":"base"})
        ])
        .is_err()
    );
    Ok(())
}
#[test]
fn reverse_and_smooth_keys() {
    let c = Clip {
        start: 20,
        len: 120,
        source: 3.,
        speed: -2.,
        ..Default::default()
    };
    assert_eq!(c.slice(20, 50, 30.).source, 9.);
    assert_eq!(c.slice(50, 140, 30.).source, 3.);
    let keys = [
        Key {
            ease: "smooth".into(),
            ..Default::default()
        },
        Key {
            frame: 100,
            value: 1.,
            ..Default::default()
        },
    ];
    assert_eq!(sample(&keys, 25., 0.), 0.15625);
}
#[test]
fn proxy_relocation_and_chronology() -> Result<()> {
    let d = tempdir()?;
    let s = Store::new(d.path().join("away.ado"))?;
    let m = Media {
        id: "X4".into(),
        name: "A.insv".into(),
        path: "Archive/A.insv".into(),
        raw: true,
        spherical: true,
        proxy: "proxies/A.mp4".into(),
        timestamp: 15,
        after: "DJI".into(),
        ..Default::default()
    };
    fs::create_dir(d.path().join("proxies"))?;
    fs::write(s.resolve(&m.proxy), b"fixture")?;
    assert!(s.locate(&m, false).is_err());
    assert!(s.locate(&m, true)?.is_file());
    let mut p = Project::default();
    p.media.push(m);
    p.media.push(Media {
        id: "DJI".into(),
        timestamp: 66,
        ..Default::default()
    });
    assert_eq!(p.chronology()?[0].id, "DJI");
    p.media[1].after = "X4".into();
    assert!(p.validate().is_err());
    Ok(())
}
#[test]
fn audio_range_and_source_protection() -> Result<()> {
    let dir = tempdir()?;
    let s = Store::new(dir.path().join("Sound.ado"))?;
    s.create()?;
    let path = dir.path().join("take.wav");
    let mut wav = hound::WavWriter::create(
        &path,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    for i in 0..48000 {
        wav.write_sample(if i % 48 < 24 { 12000i16 } else { -12000i16 })?
    }
    wav.finalize()?;
    let before = fs::read(&path)?;
    let m = probe(&s, &path)?;
    let cancel = Default::default();
    let v = analyze(&s, &m, &cancel)?;
    assert_eq!(v["waveform_20hz"].as_array().unwrap().len(), 20);
    let result = api::call(
        &s,
        &json!({"action":"apply","revision":0,"ops":[{"op":"add_media","value":m},{"op":"place","value":{"id":"a","media":m.id,"track":"A1","start":15,"len":30,"keys":{"pan":[{"frame":0,"value":-1},{"frame":30,"value":1}]}}}]}),
        &cancel,
        |_| {},
    )?;
    assert_eq!(result["end"], 45);
    let p = s.read()?;
    let out = dir.path().join("mix.wav");
    let o = Output {
        start: 0,
        end: 30,
        ..Default::default()
    };
    assert!(export(&s, &p, o.clone(), &path, &cancel, |_| {}).is_err());
    export(&s, &p, o, &out, &cancel, |_| {})?;
    let mut reader = hound::WavReader::open(out)?;
    assert_eq!(reader.duration(), 48000);
    let samples = reader.samples::<i32>().collect::<Result<Vec<_>, _>>()?;
    assert!(samples[..48000].iter().all(|x| *x == 0));
    assert!(samples[48000..].iter().any(|x| *x != 0));
    assert_eq!(fs::read(path)?, before);
    Ok(())
}

#[test]
fn container_timing_and_proxy_pipeline() -> Result<()> {
    let dir = tempdir()?;
    let s = Store::new(dir.path().join("trip.ado"))?;
    let path = dir.path().join("sample.mp4");
    let cancel = Default::default();
    run(
        ff().args([
            "-f",
            "lavfi",
            "-i",
            "color=size=320x160:rate=30:duration=2",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=d=2",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
        ])
        .arg(&path),
        &cancel,
    )?;
    let mut m = probe(&s, &path)?;
    m.spherical = true;
    let mut p = s.create()?;
    p.settings.proxy_width = 160;
    let proxy = prepare(&s, &m, &p.settings, &cancel, false)?;
    m.proxy = proxy["proxy"].as_str().unwrap().into();
    let mut q = api::source(&p, &m)?;
    let id = q.clips.last().unwrap().id.clone();
    q=q.apply(&[
 json!({"op":"clip","id":id,"value":{"keys":{"yaw":[{"frame":0,"value":0},{"frame":20,"value":15}]},"fade":4}}),
 json!({"op":"place","value":{"track":"FX","len":30,"effects":[{"kind":"grade","params":{"exposure":0.15}},{"kind":"blur"}]}}),
 json!({"op":"place","value":{"track":"T1","start":5,"len":12,"text":"Road"}})
 ])?;
    let dest = dir.path().join("final.mp4");
    let o = Output {
        width: 320,
        height: 180,
        end: 30,
        ..Default::default()
    };
    export(&s, &q, o.clone(), &dest, &cancel, |_| {})?;
    let out = probe(&s, &dest)?;
    assert_eq!((out.width, out.height), (320, 180));
    assert!(out.audio);
    assert!((out.duration - 1.).abs() < 0.05);
    let offline = dir.path().join("elsewhere.mp4");
    fs::rename(&path, &offline)?;
    let dest = dir.path().join("preview.mp4");
    assert!(export(&s, &q, o.clone(), &dest, &cancel, |_| {}).is_err());
    export(
        &s,
        &q,
        Output { preview: true, ..o },
        &dest,
        &cancel,
        |_| {},
    )?;
    assert!(probe(&s, &dest)?.audio);
    Ok(())
}

#[test]
fn two_lens_draft_is_preview_only() -> Result<()> {
    let dir = tempdir()?;
    let s = Store::new(dir.path().join("travel.ado"))?;
    let mut p = s.create()?;
    p.settings.proxy_width = 320;
    let path = dir.path().join("VID_20260402_070000_00_001.insv");
    let cancel = Default::default();
    run(
        ff().args([
            "-f",
            "lavfi",
            "-i",
            "color=size=160x160:rate=30:duration=1",
            "-map",
            "0:v",
            "-map",
            "0:v",
            "-c:v",
            "libx264",
            "-f",
            "mp4",
        ])
        .arg(&path),
        &cancel,
    )?;
    let mut m = probe(&s, &path)?;
    assert!(m.raw && m.spherical);
    let v = draft_sphere(&s, &m, &p.settings, &cancel)?;
    m.proxy = v["proxy"].as_str().unwrap().into();
    assert!(s.locate(&m, false).is_err());
    let draft = probe(&s, &s.locate(&m, true)?)?;
    assert_eq!(draft.width, 2 * draft.height);
    let a = analyze(&s, &m, &cancel)?;
    assert_eq!(analyze(&s, &m, &cancel)?, a);
    Ok(())
}
#[test]
fn linked_append_uses_video_end() -> Result<()> {
    let mut p = Project::default();
    let m = Media {
        id: "source".into(),
        width: 1920,
        height: 1080,
        duration: 3.,
        audio: true,
        ..Default::default()
    };
    p.media.push(m.clone());
    let q = p.apply(&p.place(&m, "V1", 0, "place", false)?)?;
    let r = q.apply(&q.place(&m, "V1", 0, "append", true)?)?;
    assert_eq!(r.clips[1].start, 90);
    assert_eq!(r.clips[2].start, 90);
    assert_eq!(r.clips[1].link, r.clips[2].link);
    Ok(())
}

#[test]
fn cache_cleanup_retains_active_changed_and_external_files() -> Result<()> {
    let dir = tempdir()?;
    let s = Store::new(dir.path().join("cache.ado"))?;
    s.create()?;
    let mut m = Media {
        id: "cam".into(),
        ..Default::default()
    };
    let cache = cache(&s, &m);
    fs::create_dir_all(&cache)?;
    for name in [
        "p-old",
        "p-current",
        "p-changed",
        "p-source",
        "draft-older",
        "voice",
    ] {
        let path = cache.join(format!("{name}.mp4"));
        fs::write(&path, b"file")?;
        fs::write(path.with_extension("proxy-hash"), fingerprint(&path)?)?;
    }
    fs::write(cache.join("p-changed.mp4"), b"new contents")?;
    fs::write(cache.join("p-external.mp4"), b"camera")?;
    m.proxy = s.relative(&cache.join("p-current.mp4"));
    m.path = s.relative(&cache.join("p-source.mp4"));
    s.change(0, "apply", &[json!({"op":"add_media","value":m})])?;
    assert!(s.clear_unused(0).is_err());
    assert_eq!(s.clear_unused(1)?, 8);
    for name in ["p-current", "p-changed", "p-source", "voice", "p-external"] {
        assert!(cache.join(format!("{name}.mp4")).exists())
    }
    assert!(!cache.join("p-old.mp4").exists());
    assert!(!cache.join("draft-older.mp4").exists());
    Ok(())
}
#[test]
fn concurrent_changes_only_one_writer_commits() -> Result<()> {
    let dir = tempdir()?;
    let s = Store::new(dir.path().join("shared.ado"))?;
    s.create()?;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let workers = ["one", "two"].map(|name| {
        let s = s.clone();
        let b = barrier.clone();
        std::thread::spawn(move || {
            b.wait();
            s.change(0, "apply", &[json!({"op":"title","value":name})])
        })
    });
    let results = workers.map(|w| w.join().unwrap());
    assert_eq!(results.iter().filter(|x| x.is_ok()).count(), 1);
    assert_eq!(s.read()?.revision, 1);
    assert_eq!(s.change(1, "undo", &[])?.title, "shared");
    Ok(())
}
