use serde::Deserialize;
use std::{path::{Path, PathBuf}, process::ExitCode};
use stick::{
    anlz::File,
    files::Unwatched,
    model::Beat,
    sound::{Block, Stream},
    tempo::{find, study, Curves, Found, Study, Tempo},
    work::each,
};

const USE: &str = "tempo SONGS.json              measure the quick tempo against grids that are right
tempo SONGS.json WEIGHTS.rs   learn the weights of both choices from these songs
SONGS.json  [{\"path\": sound file, \"anlz\": its ANLZ0000.DAT from Rekordbox}, …]";

#[derive(Deserialize)]
struct Song {
    path: PathBuf,
    anlz: PathBuf,
}

struct Choice {
    rows: Vec<Vec<f64>>,
    right: Vec<bool>,
}

fn listen(path: &Path) -> stick::model::Result<Curves> {
    let mut stream = Stream::open(path)?;
    let mut tempo = Tempo::new(stream.rate());
    let (mut block, mut mono) = (Block::default(), vec![]);
    while stream.next(&mut block)? {
        block.mono(&mut mono);
        tempo.push(&mono);
    }
    Ok(tempo.curves())
}

fn off(beats: &[Beat], at: usize, found: &Found) -> (f64, i64) {
    let time = f64::from(beats[at].at);
    let beat = 60_000. / found.bpm;
    let count = ((time - found.first * 1000.) / beat).round();
    (found.first * 1000. + count * beat - time, (count as i64 - i64::from(beats[at].count) + 1).rem_euclid(4))
}

fn middle(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(f64::MAX)
}

fn measure(answers: &[(Vec<Beat>, Option<Found>)]) {
    let mut counts = std::collections::BTreeMap::<&str, usize>::new();
    let mut add = |name, yes: bool| *counts.entry(name).or_default() += usize::from(yes);
    for (beats, found) in answers {
        let Some(found) = found else { add("nothing found", true); continue };
        let bpm = f64::from(beats[beats.len() / 2].tempo) / 100.;
        let part = found.bpm / bpm;
        let same = (part - 1.).abs() <= 0.002;
        let octave = (part - 0.5).abs() <= 0.001 || (part - 2.).abs() <= 0.004;
        add("same tempo", same);
        add("the same number", (found.bpm - bpm).abs() < 0.006);
        add("half or double", octave);
        add("another tempo", !same && !octave);
        add("not sure", !found.sure);
        add("not sure and wrong", !found.sure && !same);
        if same && beats.len() > 20 {
            let ends = [4..12, beats.len() - 12..beats.len() - 4].map(|part| middle(part.map(|at| off(beats, at, found).0).collect()));
            let near = ends[0].abs().max(ends[1].abs()) <= 5.5;
            let one = off(beats, beats.len() / 2, found).1 == 0;
            add("within 5 ms at both ends", near);
            add("no drift", (ends[0] - ends[1]).abs() <= 5.5);
            add("the right 1", one);
            add("all right", near && one);
        }
    }
    println!("{} songs", answers.len());
    counts.iter().for_each(|(name, count)| println!("{count:6}  {name}"));
}

fn choices(all: &[(Vec<Beat>, Option<Study>)]) -> [Vec<Choice>; 2] {
    let mut out = [vec![], vec![]];
    for (beats, study) in all {
        let Some(study) = study else { continue };
        let bpm = f64::from(beats[beats.len() / 2].tempo) / 100.;
        let right = study.tempos.iter().map(|(own, _)| (own / bpm - 1.).abs() < 0.012).collect();
        out[0].push(Choice { rows: study.tempos.iter().map(|(_, row)| row.clone()).collect(), right });
        let one = beats[beats.len() / 2..].iter().find(|beat| beat.count == 1);
        if let Some(one) = one.filter(|_| (30. / study.half / bpm - 1.).abs() < 0.002) {
            let place = (f64::from(one.at) / 1000. - study.start) / study.half;
            if (place - place.round()).abs() * study.half < 0.06 {
                let right = (0..8).map(|at| at == (place.round() as i64).rem_euclid(8)).collect();
                out[1].push(Choice { rows: study.places.clone(), right });
            }
        }
    }
    out.map(|part| part.into_iter().filter(|choice| choice.right.contains(&true)).collect())
}

fn learn(choices: &[Choice], less: f64) -> Vec<f64> {
    let size = choices.first().map_or(0, |choice| choice.rows[0].len());
    let (mut weights, mut speed, mut spread) = (vec![0.; size], vec![0.; size], vec![0.; size]);
    for step in 1..=2000 {
        let mut slope: Vec<f64> = weights.iter().map(|weight| less * weight).collect();
        for choice in choices {
            let scores: Vec<f64> = choice.rows.iter().map(|row| row.iter().zip(&weights).map(|(a, b)| a * b).sum()).collect();
            let top = scores.iter().copied().fold(f64::MIN, f64::max);
            let share: Vec<f64> = scores.iter().map(|score| (score - top).exp()).collect();
            let all: f64 = share.iter().sum();
            let good: f64 = share.iter().zip(&choice.right).filter(|(_, right)| **right).map(|(share, _)| share).sum::<f64>().max(1e-300);
            for ((row, share), right) in choice.rows.iter().zip(&share).zip(&choice.right) {
                let much = (share / all - if *right { share / good } else { 0. }) / choices.len() as f64;
                slope.iter_mut().zip(row).for_each(|(slope, value)| *slope += much * value);
            }
        }
        for at in 0..size {
            speed[at] = 0.9 * speed[at] + 0.1 * slope[at];
            spread[at] = 0.999 * spread[at] + 0.001 * slope[at] * slope[at];
            weights[at] -= 0.02 * (speed[at] / (1. - 0.9_f64.powi(step))) / ((spread[at] / (1. - 0.999_f64.powi(step))).sqrt() + 1e-8);
        }
    }
    weights.iter().map(|weight| (weight * 1000.).round() / 1000.).collect()
}

fn run(songs: &str, weights: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    let songs: Vec<Song> = serde_json::from_slice(&std::fs::read(songs)?)?;
    let grid = |at: usize| -> stick::model::Result<Vec<Beat>> { File::read(&std::fs::read(&songs[at].anlz)?)?.beats().map_or_else(|| stick::model::refuse("No beats"), Ok) };
    let Some(file) = weights else {
        measure(&each(songs.len(), &Unwatched, &|at, _| Ok((grid(at)?, find(&listen(&songs[at].path)?, 0.))))?);
        return Ok(());
    };
    let all = each(songs.len(), &Unwatched, &|at, _| {
        let beats = grid(at)?;
        let bpm = f64::from(beats[beats.len() / 2].tempo) / 100.;
        Ok((beats, study(&listen(&songs[at].path)?, bpm)))
    })?;
    let [tempos, places] = choices(&all);
    let (tempo, place) = (learn(&tempos, 0.003), learn(&places, 0.01));
    let text = format!("pub const TEMPO: [f64; super::feel::SIZE] = {tempo:?};\npub const PLACE: [f64; super::place::SIZE] = {place:?};\n");
    println!("Learned from {} tempos and {} places", tempos.len(), places.len());
    Ok(std::fs::write(file, text)?)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match &args[..] {
        [songs] => run(songs, None),
        [songs, weights] => run(songs, Some(weights)),
        _ => Err(USE.into()),
    };
    done.map_or_else(|error| { eprintln!("{error}"); ExitCode::FAILURE }, |()| ExitCode::SUCCESS)
}
