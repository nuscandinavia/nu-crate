use super::*;

const SOFT: [f64; 2] = [0.005, 0.003];
const LONGEST: f64 = 0.03;
const SHORTEST: f64 = 0.001;
const USUAL: f64 = 0.004;
const APART: f64 = 0.1;
const TRUST: f64 = 0.5;
const DRIFT: f64 = 0.00005;
const FADES: f64 = 0.5;
const SHRINK: f64 = 0.998;
const CALM: f64 = 0.2;
const LOOSE: f64 = 0.0005;
const SPEEDS: f64 = 0.1;
const SLOWS: f64 = 0.3;
const RUSH: f64 = 4.;
const EASE: f64 = 0.004;
const QUIET: f64 = 0.1;
const NEAR: f64 = 0.004;
const RESTS: f64 = 0.002;
const QUICK: f64 = 0.03;
const BLINK: f64 = 0.04;
const SHORT: f64 = 0.0001;
const MOST: usize = 512;
const STEPS: usize = 256;
const WINDOW: usize = 8192;
const FASTEST: f64 = 64.;

#[derive(Clone, Copy)]
struct Soft {
    past: [f64; MOST],
    size: usize,
    next: usize,
    sum: f64,
}

impl Soft {
    fn new(size: usize) -> Self {
        Soft { past: [0.; MOST], size: size.clamp(1, MOST), next: 0, sum: 0. }
    }

    fn lag(&self) -> f64 {
        (self.size - 1) as f64 / 2.
    }

    fn fill(&mut self, now: f64, speed: f64) {
        self.next = 0;
        for (i, x) in self.past[..self.size].iter_mut().rev().enumerate() {
            *x = now - speed * i as f64;
        }
        self.sum = self.past[..self.size].iter().sum();
    }

    #[inline]
    fn next(&mut self, x: f64) -> f64 {
        let old = std::mem::replace(&mut self.past[self.next], x);
        self.next = if self.next + 1 == self.size { 0 } else { self.next + 1 };
        self.sum += x - old;
        self.sum / self.size as f64
    }
}

#[derive(Clone, Copy, Default)]
struct Step {
    from: f64,
    to: f64,
    by: f64,
}

#[derive(Clone, Copy)]
struct Run {
    from: f64,
    to: f64,
    speed: f64,
    goal: f64,
    slow: f64,
    still: bool,
}

impl Run {
    fn moved(&self, until: f64) -> f64 {
        Run { speed: 0., ..*self }.far((until.ceil() - self.from.ceil()).max(0.))
    }

    fn far(&self, frames: f64) -> f64 {
        self.goal * frames + (self.speed - self.goal) * self.slow * -(-frames / self.slow).exp_m1()
    }
}

#[derive(Clone, Copy)]
struct Path {
    steps: [Step; STEPS],
    first: usize,
    count: usize,
    run: Option<Run>,
    keep: f64,
    rest: f64,
    raw: f64,
    still: usize,
    soft: [Soft; 2],
    place: f64,
    speed: f64,
    level: [f32; 2],
}

impl Path {
    fn new(rate: f64) -> Self {
        Path {
            steps: [Step::default(); STEPS],
            first: 0,
            count: 0,
            run: None,
            keep: 0.,
            rest: 0.,
            raw: 0.,
            still: 0,
            soft: SOFT.map(|long| Soft::new((long * rate) as usize)),
            place: 0.,
            speed: 0.,
            level: [0.; 2],
        }
    }

    fn width(&self) -> usize {
        self.soft.iter().map(|soft| soft.size).sum()
    }

    fn start(&mut self, at: f64, speed: f64) {
        let lag = self.soft.iter().map(Soft::lag).sum::<f64>();
        (self.first, self.count, self.run, self.still) = (0, 0, None, 0);
        let mut now = at + speed * (lag - 1.);
        (self.rest, self.raw) = (now, now);
        for soft in &mut self.soft {
            soft.fill(now, speed);
            now -= speed * soft.lag();
        }
        (self.place, self.speed) = (at - speed, speed);
    }

    fn drive(&mut self, run: Run) {
        self.keep = (-1. / run.slow).exp();
        self.run = Some(run);
    }

    fn fold(&mut self, now: f64) {
        let Some(run) = self.run.take().filter(|run| run.to < f64::MAX && self.count < STEPS) else { return };
        let from = run.from.max(now).ceil();
        let long = (run.to - from).ceil();
        if long > 0. {
            self.first = (self.first + STEPS - 1) % STEPS;
            self.steps[self.first] = Step { from: from - 1., to: from - 1. + long, by: run.far(long) };
            self.count += 1;
        }
    }

    fn end(&self) -> f64 {
        self.rest + (0..self.count).map(|i| self.steps[(self.first + i) % STEPS].by).sum::<f64>()
    }

    fn last(&mut self) -> Option<&mut Step> {
        let at = (self.first + self.count).checked_sub(1)? % STEPS;
        (self.count > 0).then(|| &mut self.steps[at])
    }

    fn push(&mut self, step: Step) {
        if self.count == STEPS {
            let last = self.last().unwrap();
            (last.to, last.by) = (step.to, last.by + step.by);
            return;
        }
        self.steps[(self.first + self.count) % STEPS] = step;
        self.count += 1;
    }

    #[inline]
    fn aim(&mut self, time: f64) -> f64 {
        if let Some(run) = &mut self.run {
            if time >= run.to {
                self.run = None;
            } else if time >= run.from {
                let over = run.speed - run.goal;
                self.rest += run.goal + over * run.slow * (1. - self.keep);
                run.speed = run.goal + over * self.keep;
            }
        }
        while self.count > 0 {
            let step = self.steps[self.first];
            if time < step.to {
                return self.rest + step.by * ((time - step.from) / (step.to - step.from)).max(0.);
            }
            self.rest += step.by;
            self.first = (self.first + 1) % STEPS;
            self.count -= 1;
        }
        self.rest
    }

    #[inline]
    fn next(&mut self, time: f64) -> f64 {
        let raw = self.aim(time);
        self.still = if raw == self.raw { self.still + 1 } else { 0 };
        self.raw = raw;
        let width = self.width();
        let place = if self.still < width {
            let [one, two] = &mut self.soft;
            two.next(one.next(raw))
        } else {
            if self.still == width {
                self.soft.iter_mut().for_each(|soft| soft.fill(raw, 0.));
            }
            raw
        };
        self.speed = place - self.place;
        self.place = place;
        place
    }
}

#[derive(Clone, Copy)]
struct Timing {
    live: bool,
    host: f64,
    tick: f64,
    now: f64,
    frames: f64,
    rate: f64,
    lead: Option<f64>,
    slack: f64,
    gaps: [f64; 3],
    last: f64,
    goal: f64,
    lag: f64,
}

impl Timing {
    fn new() -> Self {
        Timing { live: false, host: 0., tick: 0., now: 0., frames: 0., rate: 44100., lead: None, slack: 0., gaps: [USUAL * 44100.; 3], last: f64::MIN, goal: 0., lag: 0. }
    }

    fn block(&mut self, host: u64, ticks: f64, now: u64, frames: usize, rate: f64) {
        (self.host, self.tick, self.now, self.rate) = (host as f64, ticks * rate, now as f64, rate);
        self.frames = (self.frames * SHRINK).max(frames as f64);
        self.live = frames > 0;
        self.lead = self.lead.map(|lead| lead + DRIFT * self.frames);
        self.slack *= (-self.frames / (FADES * rate)).exp();
    }

    fn read(&mut self, stamp: f64) -> f64 {
        let age = (self.host - stamp) * self.tick;
        if !self.live || stamp <= 0. || age.abs() > TRUST * self.rate {
            return self.now - self.lead.unwrap_or(0.);
        }
        let lead = self.lead.map_or(age, |lead| lead.min(age));
        self.lead = Some(lead);
        self.slack = self.slack.max(age - lead - self.frames).min(LONGEST * self.rate);
        self.now - age
    }

    fn wait(&self) -> f64 {
        let [a, b, c] = self.gaps;
        a.max(b).min(a.min(b).max(c))
    }

    fn need(&self) -> f64 {
        self.lead.unwrap_or(0.) + self.frames + self.slack + self.wait()
    }

    fn settle(&mut self) {
        let (need, loose) = (self.need(), LOOSE * self.rate);
        if !(need..need + loose).contains(&self.goal) {
            self.goal = need + loose / 2.;
        }
    }

    fn begin(&mut self) {
        self.last = f64::MIN;
        self.settle();
        self.lag = self.goal;
    }

    fn turn(&mut self, stamp: f64) -> Option<f64> {
        let gap = stamp - self.last;
        self.last = stamp;
        if gap > APART * self.rate {
            self.gaps = [self.wait().clamp(SHORTEST * self.rate, USUAL * self.rate); 3];
            self.settle();
            self.lag = self.goal;
            return None;
        }
        self.gaps = [gap.clamp(SHORTEST * self.rate, LONGEST * self.rate), self.gaps[0], self.gaps[1]];
        self.settle();
        self.lag += ((self.goal - self.lag) * CALM).clamp(-SPEEDS * gap.max(0.), SLOWS * gap.max(0.));
        Some(gap)
    }
}

pub(super) struct Hand {
    pub on: bool,
    held: bool,
    pub(super) resume: bool,
    zero: f64,
    path: Path,
    time: Timing,
    window: [Wave; 2],
}

pub(super) struct Kept(f64, Path);

impl Hand {
    pub(super) fn new() -> Self {
        Hand {
            on: false,
            held: false,
            resume: false,
            zero: 0.,
            path: Path::new(44100.),
            time: Timing::new(),
            window: [Wave::new(WINDOW), Wave::new(WINDOW)],
        }
    }

    pub(super) fn block(&mut self, host: u64, ticks: f64, now: u64, frames: usize, rate: f64) {
        self.time.block(host, ticks, now, frames, rate);
    }

    pub(super) fn copy(&mut self, other: &Hand) {
        (self.on, self.held, self.resume, self.zero) = (other.on, other.held, other.resume, other.zero);
        (self.path, self.time) = (other.path, other.time);
    }

    pub(super) fn state(&self) -> u32 {
        if self.on { 2 - self.held as u32 } else { 0 }
    }

    pub(super) fn keep(&self) -> Option<Kept> {
        self.on.then_some(Kept(self.zero, self.path))
    }

    pub(super) fn back(&mut self, kept: Option<Kept>) {
        if let Some(Kept(zero, path)) = kept {
            (self.zero, self.path) = (zero, path);
        }
    }
}

impl Deck {
    pub(super) fn reopen(&mut self, rate: f64) {
        let hand = &mut self.hand;
        let at = hand.path.end();
        (hand.path, hand.time) = (Path::new(rate), Timing::new());
        if hand.on && hand.held {
            hand.path.start(at, 0.);
        } else if hand.on {
            (hand.on, self.playing) = (false, hand.resume);
        }
    }

    fn ends(&self) -> f64 {
        unsafe { self.tape.reel.as_ref() }.map_or(0., |reel| (reel.frames as f64 - SHORT * reel.rate).max(0.))
    }

    fn loops(&self, at: f64) -> bool {
        self.head.span.is_some_and(|(a, b)| (a..b).contains(&at))
    }

    fn tempo(&self) -> f64 {
        self.heading() * self.base * self.glide.target
    }

    unsafe fn hold(&mut self, stamp: f64) {
        if self.hand.on && self.hand.held {
            return;
        }
        let at = self.hand.time.read(stamp);
        self.hand.time.begin();
        if self.hand.on {
            let (time, path) = (&self.hand.time, &mut self.hand.path);
            let when = (at + time.lag).max(time.now);
            if let Some(run) = &mut path.run {
                run.to = run.to.min(when);
                let (still, by) = (run.still && when - run.from < BLINK * time.rate, -run.moved(when));
                if still && by != 0. {
                    path.push(Step { from: when, to: when + time.wait(), by });
                }
            }
            self.hand.held = true;
            return;
        }
        let speed = if self.playing { self.heading() * self.base * self.glide.speed(self.now as f64) } else { 0. };
        let slips = self.slips();
        self.touch(false);
        self.hop = None;
        self.hand.resume = self.playing;
        self.playing = false;
        self.waiting = false;
        self.stretching = false;
        self.gripped();
        if !slips {
            self.glide.snap(self.glide.target);
        }
        let hand = &mut self.hand;
        (hand.on, hand.held, hand.zero) = (true, true, self.head.at + self.head.skew);
        self.head.skew = 0.;
        hand.path = Path::new(hand.time.rate);
        hand.path.start(0., speed);
        hand.path.level = [(speed != 0.) as u8 as f32; 2];
        if speed != 0. {
            let when = (at + hand.time.lag).max(hand.time.now);
            hand.path.drive(Run { from: hand.time.now, to: when, speed, goal: speed, slow: 1., still: false });
        }
        self.head.wrapped |= self.loops(self.head.at);
    }

    fn aimed(&self) -> f64 {
        let (hand, now) = (&self.hand, self.hand.time.now);
        let rest = hand.path.run.map_or(0., |run| {
            let from = run.from.max(now).ceil();
            if run.to > from && run.to < f64::MAX { run.far((run.to - from).ceil()) } else { 0. }
        });
        hand.path.end() + rest
    }

    fn turn(&mut self, by: f64, stamp: f64) {
        if !self.hand.held || !by.is_finite() {
            return;
        }
        let aimed = self.aimed();
        let at = self.hand.zero + aimed;
        let round = self.head.wrapped || self.head.span.is_some_and(|(a, _)| at > a + 2. * Kernel::HALF);
        let round = round && self.head.span.is_some();
        let by = if round { by } else { (at + by).clamp(0., self.ends()) - at };
        let stamp = self.hand.time.read(stamp);
        let gap = self.hand.time.turn(stamp);
        let (time, path) = (&self.hand.time, &mut self.hand.path);
        let start = path.run.map_or(time.now, |run| run.to).max(time.now);
        let before = path.last().map_or(start, |last| last.to.max(start));
        let to = (stamp + time.lag).max(before + (gap.unwrap_or(time.wait()) / RUSH).max(1.));
        let wide = gap.map_or(time.wait(), |_| LONGEST * time.rate);
        path.push(Step { from: before.max(to - wide), to, by });
    }

    fn release(&mut self, speed: f64, slow: f64, stamp: f64) {
        if !self.hand.on || !self.hand.held {
            return;
        }
        if slow <= 0. && self.returns().is_some() {
            return unsafe { self.leave(true) };
        }
        let stamp = self.hand.time.read(stamp);
        let (time, rate) = (self.hand.time, self.source());
        let goal = if self.hand.resume { self.tempo() } else { 0. };
        let path = &mut self.hand.path;
        path.fold(time.now);
        let last = path.last().map_or(time.now, |last| last.to);
        let from = (stamp + time.lag).max(last).max(time.now);
        let speed = if speed.is_finite() { speed * rate / time.rate } else { 0. };
        let slow = if slow > 0. { slow } else { QUICK } * time.rate;
        path.drive(Run { from, to: f64::MAX, speed, goal, slow, still: speed == 0. });
        self.hand.held = false;
    }

    unsafe fn leave(&mut self, jump: bool) {
        let back = self.returns();
        self.touch(jump || back.is_some());
        self.playing = self.hand.resume;
        self.hand.on = false;
        self.hand.held = false;
        self.head = back.unwrap_or(self.head);
        self.head.skew = 0.;
    }

    fn alight(&mut self) {
        self.hand.zero = self.head.at;
        let speed = self.hand.path.run.filter(|run| run.from <= self.hand.time.now).map_or(0., |run| run.speed);
        self.hand.path.start(0., speed);
        self.head.wrapped |= self.loops(self.head.at);
    }

    pub(super) unsafe fn steer(&mut self, code: u32, value: [f64; 3]) -> bool {
        let [a, b, c] = value;
        match code {
            32 => self.hold(a),
            33 => self.turn(a * self.source(), b),
            34 => self.release(a, b, c),
            _ if !self.hand.on => return false,
            0 => self.hand.resume = true,
            1 if self.hand.held => self.hand.resume = false,
            1 => {
                self.hand.resume &= !self.slip.on;
                self.leave(true);
                self.playing = false;
            }
            2 | 3 | 7 | 8 | 14 | 15 if !self.hand.held => {
                self.leave(true);
                return false;
            }
            2 | 3 | 7 | 8 | 14 | 15 => {
                self.touch(true);
                return false;
            }
            4 if self.slips() => self.glide.target = a,
            4 => self.glide.snap(a),
            6 => {
                let rate = self.source();
                let mut next = self.head;
                next.span = (b > a).then_some((a * rate, b * rate));
                next.wrapped &= next.span.is_some_and(|new| self.head.span.is_some_and(|old| old.0 == new.0));
                next.advance(0.);
                if next.at != self.head.at {
                    self.touch(true);
                }
                self.hand.zero += next.at - self.head.at;
                self.head = next;
                self.head.wrapped |= self.loops(self.head.at);
            }
            11 => {
                self.leave(true);
                self.playing = false;
                return false;
            }
            _ => return false,
        }
        true
    }

    pub(super) fn steered(&mut self, code: u32) {
        if self.hand.on && matches!(code, 2 | 3 | 7 | 8 | 14 | 15) {
            if matches!(code, 2 | 3 | 14) {
                self.gripped();
            }
            self.alight();
        }
    }

    pub(super) unsafe fn swing(&mut self, frames: usize) {
        if !self.hand.on {
            return;
        }
        if frames == 0 {
            let at = self.aimed();
            let end = self.hand.path.run.filter(|run| run.to == f64::MAX).map_or(0., |run| (run.speed - run.goal) * run.slow);
            self.hand.path.start(at + end, 0.);
            self.wrap();
            if !self.hand.held {
                self.head = self.returns().unwrap_or(self.head);
                (self.hand.on, self.playing) = (false, self.hand.resume);
            }
            return;
        }
        let (now, goal) = (self.hand.time.now, self.tempo());
        let width = self.hand.path.width() as f64;
        if !self.hand.held {
            let (resume, ends, back) = (self.hand.resume, self.ends(), self.rev.back);
            let file = self.hand.zero + self.hand.path.rest;
            let round = self.head.wrapped && self.head.span.is_some();
            if let Some(run) = &mut self.hand.path.run {
                run.goal = if resume { goal } else { 0. };
                if !round && run.from <= now {
                    if file <= 0. && run.speed < 0. {
                        run.speed = 0.;
                        self.hand.path.rest = -self.hand.zero;
                        if resume && back {
                            return self.leave(false);
                        }
                    } else if file >= ends && run.speed > 0. {
                        run.speed = 0.;
                        run.goal = 0.;
                        self.hand.path.rest = ends - self.hand.zero;
                        if resume && !back {
                            return self.leave(false);
                        }
                    }
                }
                let done = run.from + width <= now;
                if resume && done && (run.speed - goal).abs() <= NEAR * goal.abs() {
                    return self.leave(false);
                }
                if !resume && run.from <= now && run.speed.abs() < RESTS * self.base {
                    self.hand.path.run = None;
                }
            } else if self.hand.path.level[1] == 0. && self.hand.path.count == 0 {
                self.leave(false);
                return;
            }
        }
        let ready = self.lies(frames);
        if ready == self.waiting {
            self.touch(true);
            self.waiting = !ready;
        }
    }

    fn lies(&self, frames: usize) -> bool {
        let Some(reel) = (unsafe { self.tape.reel.as_ref() }) else { return true };
        let path = &self.hand.path;
        let (mut low, mut high, mut fast) = (path.place, path.place, path.speed.abs());
        let mut see = |at: f64| (low, high) = (low.min(at), high.max(at));
        see(path.raw);
        see(path.end());
        if let Some(run) = path.run {
            see(path.end() + run.far(frames as f64));
            fast = fast.max(run.speed.abs()).max(run.goal.abs());
        }
        for i in 0..path.count {
            let step = path.steps[(path.first + i) % STEPS];
            fast = fast.max((step.by / (step.to - step.from)).abs());
        }
        let more = fast * TAIL as f64 + Kernel::HALF * fast.clamp(1., FASTEST) + 8.;
        let (low, high) = (self.hand.zero + low - more, self.hand.zero + high + more);
        match self.head.span {
            Some((a, b)) if self.head.wrapped && (low < a || high >= b) => {
                let wide = b - a;
                if high - low >= wide {
                    return reel.has(a, b);
                }
                let (from, to) = (a + (low - a).rem_euclid(wide), a + (high - a).rem_euclid(wide));
                if from <= to { reel.has(from, to) } else { reel.has(a, to) && reel.has(from, b) }
            }
            Some((a, b)) if high >= b => reel.has(low, b) && reel.has(a, (a + high - b).min(b)),
            _ => reel.has(low, high),
        }
    }

    fn wrap(&mut self) {
        let mut at = self.hand.zero + self.hand.path.place + self.hand.path.speed;
        match self.head.span {
            Some((a, b)) if at >= b || at < a && self.head.wrapped => {
                let to = a + (at - a).rem_euclid(b - a);
                self.hand.zero += to - at;
                self.head.wrapped = true;
                at = to;
            }
            Some((a, b)) => self.head.wrapped |= at > a + 2. * Kernel::HALF * self.hand.path.speed.abs().max(1.) && at < b,
            None => at = at.clamp(0., self.ends()),
        }
        self.head.at = at;
    }

    pub(super) unsafe fn scratch(&mut self, left: &mut [f32], right: &mut [f32]) {
        let ease = 1. - (-1. / (EASE * self.hand.time.rate) as f32).exp();
        let loud = 1. / (QUIET * self.base) as f32;
        for (part, (left, right)) in left.chunks_mut(TICK).zip(right.chunks_mut(TICK)).enumerate() {
            let now = (self.now + (part * TICK) as u64) as f64;
            let mut at = [0f64; TICK];
            let mut fast = [0f64; TICK];
            let mut level = [0f32; TICK];
            let (mut low, mut high, mut most) = (f64::MAX, f64::MIN, 0f64);
            for i in 0..left.len() {
                let path = &mut self.hand.path;
                at[i] = path.next(now + i as f64);
                fast[i] = path.speed.abs();
                let goal = (fast[i] as f32 * loud).min(1.);
                path.level[0] += (goal - path.level[0]) * ease;
                path.level[1] += (path.level[0] - path.level[1]) * ease;
                if goal == 0. && path.level[0] < 1e-5 && path.level[1] < 1e-5 {
                    path.level = [0.; 2];
                } else if goal == 1. && path.level[1] > 0.99999 {
                    path.level = [1.; 2];
                }
                level[i] = path.level[1];
                (low, high, most) = (low.min(at[i]), high.max(at[i]), most.max(fast[i]));
            }
            let zero = self.hand.zero;
            let silent = self.waiting || level[..left.len()].iter().all(|x| *x == 0.);
            match unsafe { self.tape.reel.as_ref() } {
                Some(reel) if !silent => {
                    let kernel = self.tape.kernel;
                    let reach = Kernel::HALF * most.clamp(1., FASTEST) + 2.;
                    let [one, two] = &mut self.hand.window;
                    let mut begin = (zero + low - reach).floor();
                    let size = (zero + high + reach - begin).ceil() as usize + 4;
                    let whole = size <= WINDOW;
                    let far = stems::RAMP as f64 * most;
                    let levels = self.tape.blend.turn(reel, &self.head, begin - far, begin + size as f64 + far, left.len());
                    if whole {
                        reel.take(&self.head, begin as i64, &mut one[..size], &mut two[..size]);
                        if let Some([from, _]) = levels {
                            self.tape.blend.mix(reel, &self.head, begin as i64, &mut one[..size], &mut two[..size], [from; 2]);
                        }
                    }
                    for i in 0..left.len() {
                        let place = zero + at[i];
                        if !whole {
                            begin = (place - reach).floor();
                            let size = (2. * reach) as usize + 6;
                            reel.take(&self.head, begin as i64, &mut one[..size], &mut two[..size]);
                            if let Some([_, goal]) = levels {
                                self.tape.blend.mix(reel, &self.head, begin as i64, &mut one[..size], &mut two[..size], [goal; 2]);
                            }
                        }
                        let [l, r] = kernel.sample(one, two, place - begin, 1. / fast[i].clamp(1., FASTEST));
                        (left[i], right[i]) = (l * level[i], r * level[i]);
                    }
                    if let Some([_, goal]) = levels.filter(|[from, goal]| whole && from != goal) {
                        reel.take(&self.head, begin as i64, &mut one[..size], &mut two[..size]);
                        self.tape.blend.mix(reel, &self.head, begin as i64, &mut one[..size], &mut two[..size], [goal; 2]);
                        for i in 0..left.len() {
                            let place = zero + at[i] - begin;
                            let next = kernel.sample(one, two, place, 1. / fast[i].clamp(1., FASTEST));
                            [left[i], right[i]] = stems::cross([left[i], right[i]], next.map(|x| x * level[i]), i, left.len());
                        }
                    }
                }
                _ => {
                    left.fill(0.);
                    right.fill(0.);
                }
            }
            self.wrap();
        }
    }

    pub(super) fn pace(&self, frames: usize) -> f64 {
        let mut path = self.hand.path;
        for i in 0..frames {
            path.next((self.now + i as u64) as f64);
        }
        if frames == 0 || !self.hand.on { 0. } else { (path.place - self.hand.path.place) / frames as f64 / self.base }
    }
}

impl Wake for Hand {
    unsafe fn wake(&self) {
        self.window.wake();
    }
}

#[cfg(test)]
mod tests;
