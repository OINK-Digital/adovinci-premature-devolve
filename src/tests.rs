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
        width: 3840,
        height: 1920,
        duration: 10.,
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
    assert_eq!(api::source(&p, &p.media[0])?.end(), 300);
    assert_eq!(p.media[0].after, "DJI");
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
    let detail = fs::read(cache(&s, &m).join("wave400.bin"))?;
    assert_eq!(detail.len(), 800);
    assert!(detail.chunks_exact(2).any(|v| v[0] > 50 && v[1] > 50));
    fs::remove_file(cache(&s, &m).join("wave400.bin"))?;
    analyze(&s, &m, &cancel)?;
    assert_eq!(fs::read(cache(&s, &m).join("wave400.bin"))?, detail);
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
            "aevalsrc=if(between(t\\,0.5\\,0.6)\\,0.6*sin(440*2*PI*t)\\,0):d=2:s=44100",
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
    let encoded = probe(&s, &s.resolve(&m.proxy))?;
    let video_duration = encoded.metadata["streams"][0]["duration"]
        .as_str()
        .unwrap()
        .parse::<f64>()?;
    assert!((video_duration - 2.).abs() < 0.001);
    let onset = |src: &std::path::Path| -> Result<usize> {
        let out = ff()
            .arg("-i")
            .arg(src)
            .args(["-vn", "-ac", "1", "-ar", "44100", "-f", "s16le", "pipe:1"])
            .output()?;
        Ok(out
            .stdout
            .chunks_exact(2)
            .position(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs() > 5000)
            .unwrap())
    };
    let source_start = onset(&path)?;
    let proxy_start = onset(&s.resolve(&m.proxy))?;
    assert!(
        source_start.abs_diff(proxy_start) < 44,
        "proxy onset {proxy_start}, original {source_start}"
    );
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
fn spherical_stabilization_is_a_video_placement_default() -> Result<()> {
    let mut p = Project::default();
    let m = Media {
        id: "sphere".into(),
        width: 3840,
        height: 1920,
        duration: 3.,
        spherical: true,
        audio: true,
        ..Default::default()
    };
    p.media.push(m.clone());
    let q = p.apply(&p.place(&m, "V1", 0, "place", true)?)?;
    let video = q.clips.iter().find(|c| c.track == "V1").unwrap();
    assert_eq!(video.effects.len(), 1);
    assert_eq!(video.effects[0].kind, "stabilize");
    assert!(q.clips.iter().filter(|c| c.track == "A1").all(|c| c.effects.is_empty()));
    assert!(api::source(&p, &m)?.clips.iter().all(|c| c.effects.is_empty()));
    let q = p.apply(&[
        json!({"op":"place","value":{"media":"sphere","track":"V1","len":30,"effects":[]}}),
        json!({"op":"place","value":{"media":"sphere","track":"V1","start":30,"len":30}}),
    ])?;
    assert!(q.clips[0].effects.is_empty());
    assert_eq!(q.clips[1].effects[0].kind, "stabilize");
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

#[test]
fn recovery_skips_broken_snapshots_and_preserves_originals() -> Result<()> {
    let root = tempdir()?;
    let s = Store::new(root.path().join("Field.ado"))?;
    s.create()?;
    let voice = s.data().join("Recordings").join("take.wav");
    fs::create_dir_all(voice.parent().unwrap())?;
    fs::write(&voice, b"keep")?;
    s.change(0,"apply",&[json!({"op":"add_media","value":{"id":"voice","name":"take.wav","path":s.relative(&voice),"duration":3.0,"audio":true}})])?;
    s.change(
        1,
        "apply",
        &[json!({"op":"place","value":{"media":"voice","track":"A1","len":90}})],
    )?;
    s.change(2, "checkpoint", &[])?;
    fs::write(&s.0, b"corrupt current project")?;
    fs::write(s.history().join("000000000002.json"), b"broken snapshot")?;
    fs::write(
        s.history().join("000000000003.json"),
        fs::read(s.history().join("000000000000.json"))?,
    )?;
    assert!(s.recover(Some(2)).is_err());
    assert!(s.recover(Some(3)).is_err());
    let cancel = Default::default();
    let versions = api::call(&s, &json!({"action":"versions"}), &cancel, |_| {})?;
    assert_eq!(versions, json!([0, 1, 2, 3]));
    let result = api::call(&s, &json!({"action":"recover"}), &cancel, |_| {})?;
    assert_eq!(result["snapshot"], 1);
    let recovered = Store::new(result["path"].as_str().unwrap())?;
    let p = recovered.read()?;
    assert_eq!(p.revision, 0);
    assert_eq!(recovered.locate(p.asset("voice")?, false)?, voice);
    assert_eq!(fs::read(&voice)?, b"keep");
    assert_eq!(fs::read(&s.0)?, b"corrupt current project");
    fs::remove_file(&s.0)?;
    assert!(s.create().is_err());
    assert_eq!(s.recover(None)?.1, 1);
    Ok(())
}

#[test]
fn travel_round_trip_preserves_camera_keys_and_brings_back_voice() -> Result<()> {
    let home = tempdir()?;
    let removable = tempdir()?;
    let away = tempdir()?;
    let s = Store::new(home.path().join("trip.ado"))?;
    let mut p = s.create()?;
    p.settings.proxy_width = 160;
    let cancel = Cancel::default();
    let source = home.path().join("clip.mp4");
    run(
        ff().args([
            "-f",
            "lavfi",
            "-i",
            "color=size=320x160:rate=30:duration=2",
            "-c:v",
            "libx264",
        ])
        .arg(&source),
        &cancel,
    )?;
    let mut m = probe(&s, &source)?;
    m.spherical = true;
    let original = m.path.clone();
    m.proxy = prepare(&s, &m, &p.settings, &cancel, false)?["proxy"]
        .as_str()
        .unwrap()
        .into();
    analyze(&s, &m, &cancel)?;
    fs::write(home.path().join("look.cube"), b"preset")?;
    s.change(
        0,
        "apply",
        &[
            json!({"op":"add_media","value":m}),
            json!({"op":"place","value":{"id":"camera","track":"V1","media":m.id,"len":30}}),
            json!({"op":"presets","value":{"creative":[{"kind":"lut","file":"look.cube"}]}}),
        ],
    )?;
    let result = api::call(
        &s,
        &json!({"action":"travel","revision":1,"path":removable.path()}),
        &cancel,
        |_| {},
    )?;
    let packed = std::path::Path::new(result["path"].as_str().unwrap());
    let moved = away.path().join("Moved project");
    fs::rename(packed.parent().unwrap(), &moved)?;
    let travel = Store::new(moved.join("Travel.ado"))?;
    let q = travel.read()?;
    assert_eq!(q.revision, 0);
    assert!(travel.locate(&q.media[0], false).is_err());
    assert!(travel.locate(&q.media[0], true)?.starts_with(&moved));
    assert!(cache(&travel, &q.media[0]).join("index.json").exists());
    assert_eq!(
        fs::read(travel.resolve(&q.presets["creative"][0].file))?,
        b"preset"
    );
    let voice = travel.data().join("Recordings").join("take.wav");
    fs::create_dir_all(voice.parent().unwrap())?;
    run(
        ff().args(["-f", "lavfi", "-i", "sine=duration=1:sample_rate=48000"])
            .arg(&voice),
        &cancel,
    )?;
    let take = probe(&travel, &voice)?;
    let analysis = analyze(&travel, &take, &cancel)?;
    let keys = json!({"yaw":[{"frame":0,"value":-10,"ease":"smooth"},{"frame":29,"value":70}]});
    let edit = travel.change(
        0,
        "apply",
        &[
            json!({"op":"clip","id":"camera","value":{"keys":keys}}),
            json!({"op":"add_media","value":take}),
            json!({"op":"place","value":{"id":"commentary","track":"A2","media":take.id,"len":30}}),
        ],
    )?;
    let options = Output {
        width: 160,
        height: 90,
        ..Default::default()
    };
    export(
        &travel,
        &edit,
        Output {
            preview: true,
            ..options.clone()
        },
        &moved.join("review.mp4"),
        &cancel,
        |_| {},
    )?;
    assert!(
        export(
            &travel,
            &edit,
            options.clone(),
            &moved.join("final.mp4"),
            &cancel,
            |_| {}
        )
        .is_err()
    );
    let result = api::call(
        &s,
        &json!({"action":"return","path":travel.0,"revision":1}),
        &cancel,
        |_| {},
    )?;
    assert_eq!(result["revision"], 2);
    let p = s.read()?;
    assert_eq!(p.media[0].path, original);
    assert_eq!(p.clips[0].at("yaw", 29., 0.), 70.);
    let copied = s.locate(p.asset(&take.id)?, false)?;
    assert!(copied.starts_with(home.path()));
    assert_eq!(fs::read(&voice)?, fs::read(&copied)?);
    assert!(crate::travel::bring_back(&s, 2, &travel.0, &cancel, |_| {}).is_err());
    away.close()?;
    let local = api::call(
        &s,
        &json!({"action":"analysis","id":take.id}),
        &cancel,
        |_| {},
    )?;
    assert_eq!(local, analysis);
    assert_eq!(
        fs::read(s.resolve(&p.presets["creative"][0].file))?,
        b"preset"
    );
    let final_path = home.path().join("final.mp4");
    export(&s, &p, options, &final_path, &cancel, |_| {})?;
    assert!(probe(&s, &final_path)?.audio);
    assert_eq!(s.change(2, "undo", &[])?.clips.len(), 1);
    assert_eq!(s.change(3, "redo", &[])?.clips.len(), 2);
    Ok(())
}

#[test]
fn missing_proxy_and_concurrent_return_never_replace_desktop() -> Result<()> {
    let home = tempdir()?;
    let target = tempdir()?;
    let s = Store::new(home.path().join("desktop.ado"))?;
    s.create()?;
    let cancel = Cancel::default();
    s.change(0,"apply",&[json!({"op":"add_media","value":{"id":"offline","name":"offline.mov","width":100,"height":100}})])?;
    assert!(crate::travel::pack(&s, 1, target.path(), &cancel, |_| {}).is_err());
    assert_eq!(fs::read_dir(target.path())?.count(), 0);
    s.change(1, "apply", &[json!({"op":"remove_media","id":"offline"})])?;
    let copy = crate::travel::pack(&s, 2, target.path(), &cancel, |_| {})?;
    let travel = Store::new(&copy)?;
    travel.change(0, "apply", &[json!({"op":"title","value":"away"})])?;
    s.change(2, "apply", &[json!({"op":"title","value":"new home edit"})])?;
    assert!(crate::travel::bring_back(&s, 3, &copy, &cancel, |_| {}).is_err());
    assert_eq!(s.read()?.title, "new home edit");
    assert_eq!(travel.read()?.title, "away");
    Ok(())
}

#[test]
#[ignore = "requires local whisper.cpp and ADOVINCI_SPEECH_FIXTURE"]
fn local_narration() -> Result<()> {
    let dir = tempdir()?;
    let s = Store::new(dir.path().join("Talk.ado"))?;
    s.create()?;
    let file = std::path::PathBuf::from(std::env::var("ADOVINCI_SPEECH_FIXTURE")?);
    let mut m = probe(&s, &file)?;
    let proxy = dir.path().join("existing.mp4");
    run(
        ff().arg("-i").arg(&file).args(["-c:a", "aac"]).arg(&proxy),
        &Cancel::default(),
    )?;
    m.path = "offline.wav".into();
    m.proxy = s.relative(&proxy);
    let original_proxy = fs::read(&proxy)?;
    s.change(0,"apply",&[json!({"op":"add_media","value":m}),json!({"op":"place","value":{"id":"voice","track":"A1","media":m.id,"start":30,"len":(m.duration*30.).round() as i64}})])?;
    let cancel = Cancel::default();
    let call = |q| api::call(&s, &q, &cancel, |_| {});
    let request = json!({"action":"transcribe","id":m.id,"summary":true});
    let summary = call(request.clone())?;
    let path = cache(&s, &m).join("transcript.json");
    let modified = path.metadata()?.modified()?;
    assert_eq!(call(request)?, summary);
    assert_eq!(path.metadata()?.modified()?, modified);
    assert_eq!(fs::read(&proxy)?, original_proxy);
    let result = call(json!({"action":"dialogue","query":"mountain","caption_track":"T1"}))?;
    println!("{result}");
    assert_eq!(result["total"], 1);
    let cue = &result["cues"][0];
    assert!(
        cue["text"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("climb")
    );
    assert_eq!(
        cue["start"],
        30 + (cue["from_ms"].as_i64().unwrap() as f64 * 0.03).round() as i64
    );
    assert_eq!(s.read()?.revision, 1);
    let p = s.change(1, "apply", result["ops"].as_array().unwrap())?;
    assert_eq!(p.clips[1].text, cue["text"]);
    assert_eq!(s.change(2, "undo", &[])?.clips.len(), 1);
    Ok(())
}

#[test]
fn timed_dialogue_and_cutaways() -> Result<()> {
    let dir = tempdir()?;
    let s = Store::new(dir.path().join("Trip.ado"))?;
    s.create()?;
    let mut ops = vec![];
    for id in ["voice", "bike", "other"] {
        let path = dir.path().join(id);
        fs::write(&path, id)?;
        let m = Media {
            id: id.into(),
            path: id.into(),
            name: id.into(),
            fingerprint: fingerprint(&path)?,
            audio: true,
            duration: 20.,
            width: if id == "bike" { 1920 } else { 0 },
            height: 1080,
            tags: if id == "bike" {
                "river".into()
            } else {
                String::new()
            },
            ..Default::default()
        };
        let d = cache(&s, &m);
        fs::create_dir_all(&d)?;
        if id == "voice" {
            fs::write(
                d.join("transcript.json"),
                json!({"fingerprint":m.fingerprint,"transcription":[
                    {"offsets":{"from":0,"to":2000},"text":"Before sunrise"},
                    {"offsets":{"from":3000,"to":5000},"text":"Crossing the river"}
                ]})
                .to_string(),
            )?;
        } else if id == "bike" {
            fs::write(d.join("index.json"),json!({"fingerprint":m.fingerprint,"inferred":{"scenes":[5.,10.],"motion_2hz":vec![11;40]}}).to_string())?;
        }
        ops.push(json!({"op":"add_media","value":m}));
    }
    ops.extend([
        json!({"op":"place","value":{"id":"voice1","media":"voice","track":"A1","source":1,"start":30,"speed":2,"len":90}}),
        json!({"op":"place","value":{"id":"voice2","media":"voice","track":"A1","start":120,"speed":-1,"len":30}}),
        json!({"op":"place","value":{"id":"unknown","media":"other","track":"A2","start":150,"len":30}}),
        json!({"op":"place","value":{"id":"base","media":"bike","track":"V1","start":0,"len":150}})
    ]);
    let p = s.change(0, "apply", &ops)?;
    let result = crate::speech::query(
        &s,
        &p,
        &json!({"caption_track":"T1","gap_frames":12,"end":200}),
    )?;
    assert_eq!(result["cues"][0]["partial"], true);
    assert_eq!(result["cues"][1]["start"], 60);
    assert_eq!(result["cues"][1]["end"], 90);
    assert_eq!(result["ops"].as_array().unwrap().len(), 1);
    assert_eq!(
        result["gaps"],
        json!([[0, 30], [45, 60], [90, 120], [180, 200]])
    );
    let captioned = p.apply(result["ops"].as_array().unwrap())?;
    assert!(crate::speech::query(&s, &captioned, &json!({"caption_track":"T1"})).is_err());
    assert_eq!(result["missing"], json!(["other"]));
    assert_eq!(result["reversed_clips"], json!(["voice2"]));
    for op in [
        json!({"op":"track","id":"A1","value":{"mute":true}}),
        json!({"op":"track","id":"A2","value":{"solo":true}}),
    ] {
        assert_eq!(
            crate::speech::query(&s, &p.apply(&[op])?, &json!({}))?["total"],
            0
        );
    }
    let search = |p: &Project| crate::broll::candidates(&s, p, &json!({"query":"River","len":30}));
    let hits = search(&p)?;
    assert_eq!(hits["total"], 2);
    assert_eq!(hits["items"][0]["source"], 7.);
    assert_eq!(hits["items"][0]["motion"], 11);
    let mut op = json!({"op":"broll","over":"V1","value":{"id":"shot","track":"V2","media":"bike","start":60,"len":30,"source":7}});
    assert_eq!(p.apply(&[op.clone()])?.clips.len(), 5);
    op["ambient"] = json!({"id":"fx","track":"A2","gain":-18});
    let q = s.change(1, "apply", &[op.clone()])?;
    assert_eq!(q.clips[4].link, q.clips[5].link);
    assert!(!q.clips[4].link.is_empty());
    assert_eq!(q.clips[4].params["gain"], -18.);
    assert_eq!(
        serde_json::to_value(&q.clips[..4])?,
        serde_json::to_value(&p.clips)?
    );
    assert_eq!(search(&q)?["total"], 3);
    op["value"]["id"] = json!("repeat");
    op["ambient"]["id"] = json!("repeatfx");
    op["value"]["start"] = json!(100);
    assert!(format!("{:#}", q.apply(&[op.clone()]).unwrap_err()).contains("already used"));
    assert!(
        s.change(
            2,
            "apply",
            &[
                json!({"op":"track","id":"A2","value":{"locked":true}}),
                json!({"op":"delete","id":"shot"}),
                op
            ]
        )
        .is_err()
    );
    assert!(!s.read()?.track("A2")?.locked);
    assert_eq!(s.change(2, "undo", &[])?.clips.len(), 4);
    Ok(())
}

fn marker_source(s: &Store, rate: u32) -> Result<Media> {
    let path = s.root().join("sync.wav");
    let mut w = hound::WavWriter::create(
        &path,
        hound::WavSpec {
            channels: 2,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    for i in 0..rate * 3 {
        let pulse = if (rate..rate + rate / 10).contains(&i) {
            if (i / 25) % 2 == 0 {
                18000i16
            } else {
                -18000i16
            }
        } else {
            0
        };
        w.write_sample(pulse)?;
        w.write_sample(pulse)?;
    }
    w.finalize()?;
    probe(s, &path)
}

#[test]
fn long_fractional_audio_export() -> Result<()> {
    let tmp = tempdir()?;
    let s = Store::new(tmp.path().join("Long.ado"))?;
    let mut p = s.create()?;
    let fps = 30000. / 1001.;
    p.settings.fps = fps;
    let rate = 44100;
    let m = marker_source(&s, rate)?;
    p.media.push(m.clone());
    let start = 17;
    let end = start + (fps * 480.).round() as i64;
    let frames = |f: i64| (f as f64 * rate as f64 * 1001. / 30000.).round() as i64;
    let mut expected = vec![];
    // Each one-second pulse onset crosses a new 30 s processing boundary.
    for i in 1..=15 {
        let at = start + i * 899 - 30;
        p.clips.push(Clip {
            media: m.id.clone(),
            track: "A1".into(),
            start: at,
            len: 80,
            ..Default::default()
        });
        expected.push(frames(at) - frames(start) + rate as i64);
    }
    p.validate()?;
    let out = tmp.path().join("long.wav");
    export(
        &s,
        &p,
        Output {
            start,
            end,
            rate,
            ..Default::default()
        },
        &out,
        &Cancel::default(),
        |_| {},
    )?;
    let mut r = hound::WavReader::open(out)?;
    assert_eq!(r.duration() as i64, frames(end) - frames(start));
    let mut actual = vec![];
    for &target in &expected {
        r.seek((target - 100) as u32)?;
        let first = r
            .samples::<i32>()
            .step_by(2)
            .take(200)
            .position(|v| v.unwrap().abs() > 100_000)
            .expect("missing sync pulse");
        actual.push(target - 100 + first as i64);
    }
    println!(
        "{} samples per channel, onset errors in samples: {:?}",
        r.duration(),
        actual
            .iter()
            .zip(&expected)
            .map(|(x, y)| x - y)
            .collect::<Vec<_>>()
    );
    assert_eq!(actual, expected);
    Ok(())
}

#[test]
fn reverse_and_tempo_onsets() -> Result<()> {
    let tmp = tempdir()?;
    let s = Store::new(tmp.path().join("Rate.ado"))?;
    let mut p = s.create()?;
    let m = marker_source(&s, 48000)?;
    p.media.push(m.clone());
    for (i, speed) in [2., 0.5, -1., -2.].into_iter().enumerate() {
        p.clips.push(Clip {
            media: m.id.clone(),
            track: "A1".into(),
            start: i as i64 * 180,
            len: (90. / f64::abs(speed)) as i64,
            speed,
            ..Default::default()
        });
    }
    p.validate()?;
    let out = tmp.path().join("tempo.wav");
    export(&s, &p, Output::default(), &out, &Cancel::default(), |_| {})?;
    let mut r = hound::WavReader::open(out)?;
    for (i, expected) in [0.5, 2., 1.9, 0.95].into_iter().enumerate() {
        r.seek(i as u32 * 6 * 48000)?;
        let first = r
            .samples::<i32>()
            .step_by(2)
            .position(|v| v.unwrap().abs() > 100_000)
            .unwrap();
        let error = first as f64 / 48000. - expected;
        println!("clip {i}, onset error {:.3} ms", error * 1000.);
        assert!(error.abs() < 0.001);
    }
    // Check the optional pitch-preserving mode by counting cycles in the
    // middle of the 960 Hz marker after stretching it to half speed.
    p.clips[1].params.insert("preserve_pitch".into(), 1.);
    let out = tmp.path().join("pitch.wav");
    export(
        &s,
        &p,
        Output {
            start: 180,
            end: 360,
            ..Default::default()
        },
        &out,
        &Cancel::default(),
        |_| {},
    )?;
    let mut r = hound::WavReader::open(out)?;
    r.seek(98400)?;
    let samples = r
        .samples::<i32>()
        .step_by(2)
        .take(2400)
        .collect::<Result<Vec<_>, _>>()?;
    let cycles = samples.windows(2).filter(|w| w[0] <= 0 && w[1] > 0).count();
    assert!((46..=50).contains(&cycles), "{cycles} cycles in 50 ms");
    Ok(())
}

#[test]
fn fractional_mux_timing() -> Result<()> {
    let tmp = tempdir()?;
    let s = Store::new(tmp.path().join("Mux.ado"))?;
    let mut p = s.create()?;
    let fps = 30000. / 1001.;
    p.settings.fps = fps;
    let m = marker_source(&s, 48000)?;
    p.media.push(m.clone());
    let start = 11;
    let end = 2777;
    let at = 2691;
    p.clips.push(Clip {
        media: m.id.clone(),
        track: "A1".into(),
        start: at,
        len: 80,
        ..Default::default()
    });
    p.validate()?;
    let dest = tmp.path().join("timing.mp4");
    let output_fps = 24.;
    export(
        &s,
        &p,
        Output {
            start,
            end,
            width: 32,
            height: 32,
            fps: output_fps,
            ..Default::default()
        },
        &dest,
        &Cancel::default(),
        |_| {},
    )?;
    let meta = probe(&s, &dest)?;
    let streams = meta.metadata["streams"].as_array().unwrap();
    let video = streams.iter().find(|v| v["codec_type"] == "video").unwrap();
    let audio = streams.iter().find(|v| v["codec_type"] == "audio").unwrap();
    let duration = (end - start) as f64 / fps;
    let count = video["nb_frames"].as_str().unwrap().parse::<i64>()?;
    let video_seconds = video["duration"].as_str().unwrap().parse::<f64>()?;
    let audio_seconds = audio["duration"].as_str().unwrap().parse::<f64>()?;
    println!("requested {duration}, video {video_seconds}, audio {audio_seconds}, frames {count}");
    assert_eq!(count, (duration * output_fps).round() as i64);
    assert!((video_seconds - duration).abs() <= 0.5 / output_fps + 0.0001);
    assert!((audio_seconds - duration).abs() < 0.001);
    let audio = ff()
        .arg("-i")
        .arg(&dest)
        .args(["-vn", "-ac", "1", "-ar", "48000", "-f", "s16le", "pipe:1"])
        .output()?;
    assert!(audio.status.success());
    let first = audio
        .stdout
        .chunks_exact(2)
        .position(|v| i16::from_le_bytes([v[0], v[1]]).unsigned_abs() > 5000)
        .unwrap();
    let delta = first as f64 / 48000. - (at - start) as f64 / fps - 1.;
    println!("AAC marker timing error {:.3} ms", delta * 1000.);
    assert!(delta.abs() < 0.001);
    Ok(())
}

#[test]
fn delayed_camera_audio_survives_seeks_and_analysis() -> Result<()> {
    let tmp = tempdir()?;
    let s = Store::new(tmp.path().join("Delay.ado"))?;
    let mut p = s.create()?;
    let pulse = marker_source(&s, 48000)?;
    let path = tmp.path().join("delayed.mov");
    let cancel = Cancel::default();
    run(
        ff().args([
            "-f",
            "lavfi",
            "-i",
            "color=s=64x32:r=30:d=4",
            "-itsoffset",
            "0.4",
            "-i",
        ])
        .arg(s.resolve(&pulse.path))
        .args(["-c:v", "libx264", "-c:a", "pcm_s16le"])
        .arg(&path),
        &cancel,
    )?;
    let mut m = probe(&s, &path)?;
    let index = analyze(&s, &m, &cancel)?;
    let peak = index["waveform_20hz"]
        .as_array()
        .unwrap()
        .iter()
        .position(|v| v.as_u64().unwrap() > 80)
        .unwrap();
    assert_eq!(peak, 28);
    p.settings.proxy_width = 64;
    let proxy = prepare(&s, &m, &p.settings, &cancel, false)?;
    m.proxy = proxy["proxy"].as_str().unwrap().into();
    p.media.push(m.clone());
    p.clips.push(Clip {
        media: m.id.clone(),
        track: "A1".into(),
        len: 120,
        ..Default::default()
    });
    for preview in [false, true] {
        for start in [0, 6, 21] {
            let dest = tmp.path().join(format!("at-{preview}-{start}.wav"));
            export(
                &s,
                &p,
                Output {
                    start,
                    end: 60,
                    preview,
                    ..Default::default()
                },
                &dest,
                &cancel,
                |_| {},
            )?;
            let mut r = hound::WavReader::open(dest)?;
            let onset = r
                .samples::<i32>()
                .step_by(2)
                .position(|v| v.unwrap().abs() > 1_000_000)
                .unwrap();
            let expected = (42 - start) * 1600;
            println!("preview {preview}, frame {start}, expected {expected}, observed {onset}");
            assert!(expected.abs_diff(onset as i64) < 48);
        }
    }
    Ok(())
}

#[test]
fn mix_measurement_finds_overloads_before_encoding() -> Result<()> {
    let tmp = tempdir()?;
    let s = Store::new(tmp.path().join("Review.ado"))?;
    s.create()?;
    let m = marker_source(&s, 48000)?;
    s.change(0,"apply",&[json!({"op":"add_media","value":m}),
        json!({"op":"place","value":{"media":m.id,"track":"A1","len":90}}),
        json!({"op":"place","value":{"media":m.id,"track":"A2","len":90,"params":{"pan":-1.0}}})])?;
    let query = |q| api::call(&s, &q, &Cancel::default(), |_| {});
    let mix = query(json!({"action":"measure","options":{"start":15,"end":60}}))?;
    println!("{mix}");
    let audio = &mix["audio"];
    assert_eq!(audio["samples_per_channel"], 72000);
    assert_eq!(audio["left"]["first_full_scale_frame"], 30);
    assert_eq!(audio["left"]["full_scale_samples"], 4800);
    assert!(audio["left"]["peak_dbfs"].as_f64().unwrap() > 0.);
    assert_eq!(audio["right"]["full_scale_samples"], 0);
    let single = query(json!({"action":"measure","id":m.id}))?;
    assert_eq!(single["audio"]["left"]["full_scale_samples"], 0);
    let quiet = query(json!({"action":"measure","options":{"start":0,"end":15}}))?;
    assert_eq!(quiet["audio"]["left"]["peak_dbfs"], serde_json::Value::Null);
    assert_eq!(s.read()?.revision, 1);
    assert!(query(json!({"action":"measure","audio":false,"frames":[90]})).is_err());
    Ok(())
}

#[test]
fn track_extract_does_not_touch_links_groups_or_neighbours() -> Result<()> {
    let tmp = tempdir()?;
    let s = Store::new(tmp.path().join("Edits.ado"))?;
    s.create()?;
    let mut ops = vec![
        json!({"op":"add_media","value":{"id":"movie","width":640,"height":360,"duration":30,"audio":true}}),
    ];
    for track in ["V1", "V2", "A1", "A2"] {
        for (i, at) in [0, 90, 210].into_iter().enumerate() {
            ops.push(json!({"op":"place","value":{"id":format!("{track}_{i}"),"media":"movie","track":track,"start":at,"len":90,"source":i*3,"group":"all","link":format!("av{i}"),"keys":{"gain":[{"frame":0,"value":0},{"frame":60,"value":6}]}}}));
        }
    }
    ops.push(json!({"op":"track","id":"V1","value":{"locked":true}}));
    let p = s.change(0, "apply", &ops)?;
    let other = |q: &Project| {
        json!(
            q.clips
                .iter()
                .filter(|c| c.track != "A1")
                .collect::<Vec<_>>()
        )
    };
    let (q, at) = p.ripple_to("A1", 120, true)?;
    assert_eq!(at, 90);
    let left = s.change(1, "apply", &[q])?;
    let clip = &left.clips[left.index("A1_1")?];
    assert_eq!((clip.start, clip.len, clip.source), (90, 60, 4.));
    assert_eq!(clip.at("gain", 0., 0.), 3.);
    assert_eq!(left.clips[left.index("A1_2")?].start, 180);
    assert_eq!(other(&left), other(&p));
    assert_eq!(json!(s.change(2, "undo", &[])?.clips), json!(p.clips));
    let (w, at) = p.ripple_to("A1", 120, false)?;
    assert_eq!(at, 120);
    let right = p.apply(&[w])?;
    let clip = &right.clips[right.index("A1_1")?];
    assert_eq!((clip.start, clip.len, clip.source), (90, 30, 3.));
    assert_eq!(right.clips[right.index("A1_2")?].start, 150);
    assert_eq!(other(&right), other(&p));
    let split = p.apply(&[json!({"op":"split","id":"A1_1","frame":111,"new_id":"after"})])?;
    assert_eq!(other(&split), other(&p));
    let cut = split.apply(&[json!({"op":"ripple","id":"after"})])?;
    assert_eq!(other(&cut), other(&p));
    assert_eq!(cut.clips[cut.index("A1_2")?].start, 141);
    let gap = p.apply(&[p.ripple_to("A1", 195, true)?.0])?;
    assert_eq!(gap.clips[gap.index("A1_2")?].start, 195);
    assert!(p.ripple_to("V1", 30, true).is_err());
    assert!(
        p.apply(&[json!({"op":"extract","track":"V1","start":120,"end":180})])
            .is_err()
    );
    assert!(p.ripple_to("A1", 0, true).is_err());
    Ok(())
}
#[test]
fn resize_respects_source_direction_and_adjacent_clips() -> Result<()> {
    for speed in [2., -2.] {
        let p=Project::default().apply(&[
            json!({"op":"add_media","value":{"id":"source","width":1280,"duration":10}}),
            json!({"op":"place","value":{"id":"item","media":"source","track":"V1","start":120,"len":60,"speed":speed,"source":2.}})])?;
        let c = &p.clips[0];
        assert_eq!(
            p.edge_bounds(c, true),
            (if speed > 0. { 90 } else { 60 }, 179)
        );
        assert_eq!(
            p.edge_bounds(c, false),
            (121, if speed > 0. { 240 } else { 210 })
        );
        let q = p.apply(&[json!({"op":"resize","id":"item","start":135,"end":180})])?;
        assert_eq!(q.clips[0].source, if speed > 0. { 3. } else { 2. });
        let r = q.apply(&[json!({"op":"resize","id":"item","start":120,"end":180})])?;
        assert_eq!(r.clips[0].source, 2.);
        let q = p.apply(&[json!({"op":"resize","id":"item","start":120,"end":165})])?;
        assert_eq!(q.clips[0].source, if speed < 0. { 3. } else { 2. });
        let neighbours = p.apply(&[
            json!({"op":"place","value":{"track":"V1","media":"source","start":5,"len":110}}),
            json!({"op":"place","value":{"track":"V1","media":"source","start":185,"len":30}}),
        ])?;
        assert_eq!(neighbours.edge_bounds(c, true), (115, 179));
        assert_eq!(neighbours.edge_bounds(c, false), (121, 185));
    }
    Ok(())
}

#[test]
fn observed_ranges_are_searchable_reusable_and_reversible() -> Result<()> {
    let tmp = tempdir()?;
    let s = Store::new(tmp.path().join("Scenes.ado"))?;
    s.create()?;
    let file = tmp.path().join("recording");
    fs::write(&file, b"metadata fixture")?;
    let m = Media {
        id: "walk".into(),
        name: "walk.mp4".into(),
        path: "recording".into(),
        duration: 61.,
        audio: true,
        width: 1920,
        height: 960,
        spherical: true,
        fingerprint: fingerprint(&file)?,
        ..Default::default()
    };
    s.change(0, "apply", &[json!({"op":"add_media","value":m})])?;
    let call = |q| api::call(&s, &q, &Cancel::default(), |_| {});
    let plan = json!({"action":"review_plan"});
    let windows = call(plan.clone())?;
    assert_eq!(windows["total"], 3);
    assert_eq!(windows["windows"][1]["request"]["start"], 900);
    let mut op = json!({"op":"observe","id":"walk","value":{"from_ms":2000,"to_ms":6000,"picture":"A cyclist crosses a bridge","tags":["crossing"],"view":{"yaw":35}}});
    s.change(1, "apply", &[op.clone()])?;
    assert_eq!(call(plan.clone())?["windows"][0]["to_ms"], 30000);
    op["value"]["sound"] = json!("water and birdsong");
    s.change(2, "apply", &[op.clone()])?;
    let todo = call(plan.clone())?;
    assert_eq!(todo["windows"][0]["to_ms"], 2000);
    assert_eq!(todo["windows"][1]["from_ms"], 6000);
    let found = call(json!({"action":"media","query":"BIRDSONG"}))?;
    assert_eq!(found["items"][0]["observations"], 1);
    let query = json!({"action":"candidates","len":60,"query":"cyclist"});
    let hits = call(query.clone())?;
    assert_eq!(hits["items"][0]["source"], 3.);
    assert_eq!(hits["items"][0]["observation"]["view"]["yaw"], 35.);
    op["value"]["to_ms"] = json!(63000);
    assert!(s.change(3, "apply", &[op]).is_err());
    s.change(3, "undo", &[])?;
    s.change(4, "undo", &[])?;
    assert_eq!(call(query)?["total"], 0);
    Ok(())
}

#[test]
fn review_uses_source_audio_and_leaves_proposal_uncommitted() -> Result<()> {
    let tmp = tempdir()?;
    let s = Store::new(tmp.path().join("Listen.ado"))?;
    s.create()?;
    let m = marker_source(&s, 48000)?;
    s.change(0, "apply", &[json!({"op":"add_media","value":m})])?;
    let call = |q| api::call(&s, &q, &Cancel::default(), |_| {});
    let q = json!({"action":"review","id":m.id,"start":15,"end":60,"width":160});
    let src = call(q.clone())?;
    assert_eq!(src["cached"], false);
    assert_eq!(src["time_origin_seconds"], 0.5);
    let again = call(q)?;
    assert_eq!(src["path"], again["path"]);
    assert_eq!(again["cached"], true);
    let ops =
        json!([{"op":"place","value":{"id":"take","media":m.id,"start":15,"track":"A1","len":60}}]);
    let proposed = call(json!({"action":"review","revision":1,"ops":ops,"width":160}))?;
    assert_eq!(proposed["contributors"][0]["clip"], "take");
    let out = std::path::Path::new(proposed["path"].as_str().unwrap());
    let meta = probe(&s, out)?;
    assert!(meta.audio && (meta.duration - 2.5).abs() < 0.025);
    let decoded = ff()
        .arg("-i")
        .arg(out)
        .args(["-vn", "-ac", "1", "-ar", "48000", "-f", "s16le", "pipe:1"])
        .output()?;
    assert!(decoded.status.success());
    let onset = decoded
        .stdout
        .chunks_exact(2)
        .position(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs() > 4000)
        .unwrap();
    assert!(onset.abs_diff(72000) < 48);
    assert!(call(json!({"action":"review","revision":0,"ops":ops})).is_err());
    assert_eq!(s.read()?.revision, 1);
    assert!(s.read()?.clips.is_empty());
    Ok(())
}

#[test]
fn linked_edits_preserve_sync_and_do_not_ripple_unrelated_tracks() -> Result<()> {
    let tmp = tempdir()?;
    let s = Store::new(tmp.path().join("Linked.ado"))?;
    s.create()?;
    let m = Media {
        id: "movie".into(),
        width: 320,
        height: 240,
        duration: 10.,
        audio: true,
        ..Default::default()
    };
    let mut ops = vec![json!({"op":"add_media","value":m})];
    for (i, start) in [0, 120, 240, 360].into_iter().enumerate() {
        for t in ["V1", "A1"] {
            ops.push(json!({"op":"place","value":{"id":format!("{t}_{i}"),"media":m.id,"track":t,"start":start,"len":90,"link":format!("pair{i}")}}))
        }
    }
    ops.push(json!({"op":"place","value":{"id":"music","media":m.id,"track":"A2","start":125,"len":170}}));
    let p = s.change(0, "apply", &ops)?;
    let closed = p.apply(&p.gap_extract("V1", 90, 120, true)?)?;
    for id in ["V1_1", "A1_1"] {
        assert_eq!(closed.clips[closed.index(id)?].start, 90);
    }
    assert_eq!(closed.clips[closed.index("music")?].start, 125);
    for previous in [true, false] {
        let (batch, _) = p.linked_ripple("V1", 150, previous, true)?;
        assert_eq!(batch.len(), 2);
        let q = p.apply(&batch)?;
        assert_eq!(q.clips[q.index("music")?].start, 125);
        assert_eq!(
            q.clips[q.index("A1_2")?].start,
            if previous { 210 } else { 180 }
        );
        assert_eq!(
            q.clips[q.index("V1_1")?].source,
            q.clips[q.index("A1_1")?].source
        );
        assert_eq!(q.sync_delta(&q.clips[q.index("A1_1")?]), Some(0));
    }
    let (split, ids) = p.linked_split(&p.clips[0], 30, true)?;
    let cut = p.apply(&split)?;
    assert_eq!(ids.len(), 2);
    assert_eq!(
        cut.clips[cut.index(&ids[0])?].link,
        cut.clips[cut.index(&ids[1])?].link
    );
    assert_ne!(cut.clips[cut.index(&ids[0])?].link, p.clips[0].link);
    let trimmed = p.apply(&p.linked_resize(&p.clips[0], true, 10, true)?)?;
    assert_eq!(trimmed.clips[0].start, trimmed.clips[1].start);
    let selected = vec![p.clips[0].clone(), p.clips[1].clone(), p.clips[4].clone()];
    let batch = p.ripple_selection(&selected, true)?;
    assert_eq!(batch.len(), 4);
    let q = s.change(1, "apply", &batch)?;
    for t in ["V1", "A1"] {
        assert_eq!(q.clips[q.index(&format!("{t}_1"))?].start, 30);
        assert_eq!(q.clips[q.index(&format!("{t}_3"))?].start, 180);
    }
    assert_eq!(json!(s.change(2, "undo", &[])?.clips), json!(p.clips));
    let locked = p.apply(&[json!({"op":"track","id":"A1","value":{"locked":true}})])?;
    assert!(locked.linked_ripple("V1", 20, true, true).is_err());
    let blocked =
        p.apply(&[json!({"op":"place","value":{"track":"A1","media":m.id,"start":10,"len":25}})])?;
    assert!(blocked.ripple_selection(&selected, true).is_err());
    let q = p.apply(&[json!({"op":"move","id":"A1_0","start":8})])?;
    assert_eq!(q.sync_delta(&q.clips[1]), Some(8));
    let synced = q.apply(&[q.resync(&q.clips[1])?])?;
    assert_eq!(synced.sync_delta(&synced.clips[1]), Some(0));
    Ok(())
}

#[test]
fn resume_queue_skips_completed_work_and_uses_proxy_without_original() -> Result<()> {
    use crate::processing::{Queue, Task};
    let tmp = tempdir()?;
    let s = Store::new(tmp.path().join("Queue.ado"))?;
    s.create()?;
    let mut m = marker_source(&s, 48000)?;
    m.proxy = m.path.clone();
    m.path = "offline.mov".into();
    let p = s.change(0, "apply", &[json!({"op":"add_media","value":m})])?;
    assert!(p.settings.auto_transcribe);
    let mut queue = Queue::default();
    for k in ["Proxy", "Index", "Auto speech", "Transcribe"] {
        queue.tasks.push_back(Task::Process(m.id.clone(), k.into()))
    }
    queue.save(&s, &mut None)?;
    let mut q = Queue::load(&s, &s.read()?)?;
    assert_eq!(q.tasks.len(), 2);
    assert!(matches!(q.tasks.pop_front(),Some(Task::Process(_,k)) if k=="Index"));
    assert!(matches!(q.tasks.pop_front(),Some(Task::Process(_,k)) if k=="Auto speech"));
    let dir = cache(&s, &m);
    fs::create_dir_all(&dir)?;
    let old = json!({"fingerprint":"earlier-proxy-hash","original":m.fingerprint,"transcription":[{"text":"ready","offsets":{"from":20,"to":450}}]});
    fs::write(dir.join("transcript.json"), serde_json::to_vec(&old)?)?;
    assert_eq!(transcript(&s, &m, &Cancel::default())?, old);
    assert_eq!(Queue::load(&s, &p)?.tasks.len(), 1);
    assert!(s.resolve(&m.proxy).is_file());
    Ok(())
}
#[test]
fn scrub_sound_is_bounded_faded_and_reverses_pairs() {
    let samples = (0..12000)
        .flat_map(|i| [i as f32, -(i as f32)])
        .collect::<Vec<_>>();
    for reverse in [true, false] {
        let audio = crate::cache::snippet(&samples, 1, 3, reverse);
        assert_eq!(audio.len(), 7680);
        assert_eq!(audio[0], 0.);
        assert_eq!(audio[7679], 0.);
        assert_eq!(audio[400], if reverse { 7799. } else { 4200. });
        assert_eq!(audio[400], -audio[401]);
    }
}

#[test]
fn resume_proxy_and_scan_from_verified_parts() -> Result<()> {
    use std::{io::Read, thread, time::Duration};
    let tmp = tempdir()?;
    let s = Store::new(tmp.path().join("Segments.ado"))?;
    s.create()?;
    let path = tmp.path().join("video.mp4");
    run(
        ff().args([
            "-f",
            "lavfi",
            "-i",
            "color=size=128x64:rate=30000/1001:duration=62",
            "-f",
            "lavfi",
            "-i",
            r"aevalsrc=if(between(t\,35\,35.25)\,0.8*sin(440*2*PI*t)\,0):d=62:s=48000",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
        ])
        .arg(&path),
        &Cancel::default(),
    )?;
    let m = probe(&s, &path)?;
    let settings = Settings {
        proxy_width: 96,
        ..Default::default()
    };
    let cancel = Cancel::default();
    let dir = cache(&s, &m);
    thread::scope(|scope| -> Result<()> {
        let handle = scope.spawn(|| prepare(&s, &m, &settings, &cancel, false));
        while !handle.is_finished() {
            if walkdir::WalkDir::new(&dir)
                .into_iter()
                .flatten()
                .any(|item| item.file_name() == "v0.hash")
            {
                cancel.cancel();
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let result = handle.join().unwrap();
        assert!(cancel.cancelled(), "{result:?}");
        assert!(result.is_err());
        Ok(())
    })?;
    let next = Cancel::default();
    let result = prepare(&s, &m, &settings, &next, false)?;
    assert!(next.restored() >= 1);
    let proxy = s.resolve(result["proxy"].as_str().unwrap());
    let info = probe(&s, &proxy)?;
    assert!(info.audio && (info.duration - m.duration).abs() < 0.05);
    let stream = ff()
        .arg("-i")
        .arg(&proxy)
        .args(["-vn", "-ac", "1", "-ar", "48000", "-f", "s16le", "pipe:1"])
        .output()?;
    assert!(stream.status.success());
    let onset = stream
        .stdout
        .chunks_exact(2)
        .position(|v| i16::from_le_bytes([v[0], v[1]]).unsigned_abs() > 4000)
        .unwrap();
    assert!(onset.abs_diff(35 * 48000) < 48, "marker at {onset}");
    for video in [true, false] {
        let mut first = crate::segments::Scan::new(&s, &m, video, &next)?;
        first.read_exact(&mut [0; 4])?;
    }
    let resumed = Cancel::default();
    let index = analyze(&s, &m, &resumed)?;
    assert_eq!(resumed.restored(), 2);
    assert!(index["waveform_20hz"].as_array().unwrap().len() >= 1240);
    assert!(index["inferred"]["motion_2hz"].as_array().unwrap().len() >= 124);
    Ok(())
}

#[test]
fn editorial_refs_survive_removal_and_abandoned_undo_branch() -> Result<()> {
    let tmp = tempdir()?;
    let s = Store::new(tmp.path().join("refs.ado"))?;
    s.create()?;
    let add = |id: &str| json!({"op":"add_media","value":{"id":id,"name":id,"width":100,"height":100,"duration":10.0}});
    s.change(0, "apply", &[add("a"), add("b")])?;
    s.change(
        1,
        "apply",
        &[json!({"op":"remove_media","id":"a"}), add("c")],
    )?;
    s.change(2, "undo", &[])?;
    s.change(3, "apply", &[add("d")])?;
    let rows = api::call(
        &s,
        &json!({"action":"media","format":"compact","fields":["ref","id"]}),
        &Cancel::default(),
        |_| {},
    )?;
    assert_eq!(rows, json!([[1, "a"], [2, "b"], [4, "d"]]));
    assert!(
        api::call(
            &s,
            &json!({"action":"media","id":3}),
            &Cancel::default(),
            |_| {}
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn proposed_overlay_and_linked_edit_share_timing_and_one_undo() -> Result<()> {
    let tmp = tempdir()?;
    let s = Store::new(tmp.path().join("cut.ado"))?;
    s.create()?;
    s.change(0,"apply",&[json!({"op":"add_media","value":{"id":"m","width":640,"height":360,"audio":true,"duration":15.0}})])?;
    let mut req = json!({"action":"audit","revision":1,"ops":[
        {"op":"append_av","media":1,"in":1.25,"out":6.25,"id":"picture","audio_id":"voice","audio_fades":3},
        {"op":"cover","target":"picture","media":1,"id":"cutaway","offset_seconds":2,"end":"target_end","in":8},
        {"op":"note","id":"review","value":"keep the pause"}
    ]});
    let call = |v: &serde_json::Value| api::call(&s, v, &Cancel::default(), |_| {});
    let report = call(&req)?;
    assert_eq!(report["applied"], false);
    assert!(s.read()?.clips.is_empty());
    req["action"] = json!("apply");
    call(&req)?;
    let p = s.read()?;
    let a = &p.clips[p.index("voice")?];
    let v = &p.clips[p.index("picture")?];
    let b = &p.clips[p.index("cutaway")?];
    assert!(!a.link.is_empty() && a.link == v.link && a.source == v.source && a.len == v.len);
    assert_eq!((a.fade, v.fade, b.start, b.end()), (3, 0, 60, 150));
    assert!(call(&req).is_err());
    let old = s.change(2, "undo", &[])?;
    assert!(old.clips.is_empty() && old.notes.is_empty());
    Ok(())
}

#[test]
fn editorial_bins_preserve_paths_and_scope_source_queries() -> Result<()> {
    let tmp = tempdir()?;
    let store = Store::new(tmp.path().join("story.ado"))?;
    store.create()?;
    let mut ops = vec![];
    for (i, bin) in ["B-Roll", "B-Roll/Ceiling", "B-Roll Archive", ""]
        .iter()
        .enumerate()
    {
        let id = format!("m{i}");
        let m = Media {
            id: id.clone(),
            name: id.clone(),
            bin: bin.to_string(),
            duration: 10.,
            audio: true,
            width: 640,
            height: 360,
            ..Default::default()
        };
        let dir = cache(&store, &m);
        fs::create_dir_all(&dir)?;
        fs::write(
            dir.join("transcript.json"),
            json!({"fingerprint":"","original":"","transcription":[
            {"text":id,"offsets":{"from":0,"to":2000}}]})
            .to_string(),
        )?;
        ops.push(json!({"op":"add_media","value":m}));
    }
    store.change(0, "apply", &ops)?;
    let call = |req| api::call(&store, &req, &Cancel::default(), |_| {});
    let brief = call(json!({"action":"briefing","format":"compact"}))?;
    assert_eq!(
        brief["bins"][2],
        json!(["B-Roll Archive", 1, 0, 0, 10, 2, 0])
    );
    assert_eq!(
        call(json!({"action":"media","format":"compact","bin":"B-Roll","fields":["ref","bin"]}))?,
        json!([[1, "B-Roll"], [2, "B-Roll/Ceiling"]])
    );
    assert_eq!(
        call(json!({"action":"media","format":"compact","bin":"","fields":["ref"]}))?,
        json!([[4]])
    );
    assert_eq!(
        call(
            json!({"action":"dialogue","scope":"source","format":"compact","bin":"B-Roll","exact_bin":true,"fields":["ref","text"]})
        )?,
        json!([[1, "m0"]])
    );
    assert!(call(json!({"action":"dialogue","bin":"B-Roll","gap_frames":30})).is_err());
    Ok(())
}
