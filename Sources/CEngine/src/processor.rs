//! The part that runs on the audio thread. It must not allocate, lock, or make system calls.

use std::mem::swap;

use triple_buffer::{Input, Output, triple_buffer};

use crate::filter::Biquad;
use crate::meter::Meter;
use crate::program::Program;

/// Coefficients are interpolated in steps of this many frames after a change.
const CHUNK: usize = 16;
const RAMP_SECONDS: f64 = 0.02;
/// Far below audibility, and far above the denormal numbers that would slow the filters down.
const SILENCE: f64 = 1e-30;

/// The last two inputs, then the last two outputs.
type SectionState = [f64; 4];

/// Everything whose size depends on the number of bands. `Programs` allocates one for each change, and frees the one that
/// it replaces, so that the audio thread does neither.
#[derive(Clone)]
struct Workspace {
    start: Program,
    current: Program,
    target: Program,
    active: [Vec<usize>; 2],
    /// For each channel, the state of each section.
    states: Vec<Vec<SectionState>>,
}

impl Workspace {
    fn new(mut target: Program, sections: usize, channels: usize) -> Self {
        for channel in &mut target.channels {
            channel.sections.resize(sections, Biquad::IDENTITY);
        }
        // Fades in from silence, as audio may already be playing.
        let mut start = target.clone();
        for channel in &mut start.channels {
            channel.gain = 0.0;
        }
        let mut workspace = Self {
            current: start.clone(),
            start,
            target,
            active: [Vec::with_capacity(sections), Vec::with_capacity(sections)],
            states: vec![vec![[0.0; 4]; sections]; channels],
        };
        workspace.find_active_sections();
        workspace
    }

    /// Carries on from where another one is.
    fn continue_from(&mut self, old: &Self) {
        for program in [&mut self.start, &mut self.current] {
            for channel in &mut program.channels {
                channel.sections.fill(Biquad::IDENTITY);
            }
            copy_program(&old.current, program);
        }
        for (old, new) in old.states.iter().zip(&mut self.states) {
            copy(old, new);
        }
        self.find_active_sections();
    }

    fn interpolate(&mut self, progress: f64) {
        for side in 0..2 {
            let (start, target) = (&self.start.channels[side], &self.target.channels[side]);
            let current = &mut self.current.channels[side];
            current.gain = start.gain + (target.gain - start.gain) * progress;
            for &index in &self.active[side] {
                current.sections[index] =
                    Biquad::interpolate(&start.sections[index], &target.sections[index], progress);
            }
        }
    }

    fn finish(&mut self) {
        copy_program(&self.target, &mut self.current);
        copy_program(&self.target, &mut self.start);
        self.find_active_sections();
    }

    fn find_active_sections(&mut self) {
        for side in 0..2 {
            let (start, target) = (&self.start.channels[side], &self.target.channels[side]);
            self.active[side].clear();
            for (index, sections) in start.sections.iter().zip(&target.sections).enumerate() {
                if sections != (&Biquad::IDENTITY, &Biquad::IDENTITY) {
                    self.active[side].push(index);
                } else {
                    for state in self.states.iter_mut().skip(side).step_by(2) {
                        state[index] = [0.0; 4];
                    }
                }
            }
        }
    }
}

/// Unlike `clone_from`, never allocates.
fn copy<T: Copy>(from: &[T], to: &mut [T]) {
    for (from, to) in from.iter().zip(to) {
        *to = *from;
    }
}

fn copy_program(from: &Program, to: &mut Program) {
    for (from, to) in from.channels.iter().zip(&mut to.channels) {
        copy(&from.sections, &mut to.sections);
        to.gain = from.gain;
    }
    to.headroom = from.headroom;
}

/// Sends programs to a `Processor` on another thread.
pub struct Programs {
    workspaces: Input<Workspace>,
    /// Never decreases, as removed sections still have to fade out.
    sections: usize,
    channels: usize,
}

impl Programs {
    pub fn write(&mut self, program: Program) {
        self.sections = self.sections.max(program.sections());
        self.workspaces.write(Workspace::new(program, self.sections, self.channels));
    }
}

pub struct Processor {
    workspaces: Output<Workspace>,
    workspace: Workspace,
    ramp_chunks: u32,
    ramp_position: u32,
}

impl Processor {
    pub fn new(program: Program, sample_rate: f64, channels: usize) -> (Programs, Self) {
        let sections = program.sections();
        let workspace = Workspace::new(program, sections, channels);
        let (input, output) = triple_buffer(&workspace);
        let ramp_chunks = (sample_rate * RAMP_SECONDS / CHUNK as f64).ceil() as u32;
        (
            Programs { workspaces: input, sections, channels },
            Self { workspaces: output, workspace, ramp_chunks, ramp_position: 0 },
        )
    }

    /// Filters interleaved audio. The output may have a different number of channels: extra ones are silent.
    pub fn process(
        &mut self,
        input: &[f32],
        input_channels: usize,
        output: &mut [f32],
        output_channels: usize,
        meter: &Meter,
    ) {
        if self.workspaces.update() {
            let new = self.workspaces.output_buffer_mut();
            new.continue_from(&self.workspace);
            swap(new, &mut self.workspace);
            self.ramp_position = 0;
        }
        output.fill(0.0);
        let channels = input_channels.min(output_channels).min(self.workspace.states.len());
        for (input, output) in input.chunks(CHUNK * input_channels).zip(output.chunks_mut(CHUNK * output_channels)) {
            let gains_before = self.workspace.current.channels.each_ref().map(|channel| channel.gain);
            self.advance_ramp();
            let Workspace { current, active, states, .. } = &mut self.workspace;
            let frames = (input.len() / input_channels).min(output.len() / output_channels);
            for channel in 0..channels {
                let side = channel % 2;
                let program = &current.channels[side];
                let gain_step = (program.gain - gains_before[side]) / frames as f64;
                let mut gain = gains_before[side];
                let mut samples = [0.0; CHUNK];
                let mut input_peak = 0f32;
                for (sample, frame) in samples.iter_mut().zip(input.chunks_exact(input_channels)) {
                    gain += gain_step;
                    input_peak = input_peak.max(frame[channel].abs());
                    *sample = f64::from(frame[channel]) * gain;
                }
                for &index in &active[side] {
                    filter(&program.sections[index], &mut states[channel][index], &mut samples[..frames]);
                }
                let mut output_peak = 0f32;
                for (sample, frame) in samples.iter().zip(output.chunks_exact_mut(output_channels)) {
                    frame[channel] = *sample as f32;
                    output_peak = output_peak.max(frame[channel].abs());
                }
                meter.record_peaks(side, input_peak, output_peak);
            }
        }
        meter.record_samples(output, output_channels);
    }

    fn advance_ramp(&mut self) {
        if self.ramp_position == self.ramp_chunks {
            return;
        }
        self.ramp_position += 1;
        if self.ramp_position == self.ramp_chunks {
            self.workspace.finish();
        } else {
            self.workspace.interpolate(f64::from(self.ramp_position) / f64::from(self.ramp_chunks));
        }
    }
}

/// Direct form I: its state is only past samples, so changing the coefficients does not make the output jump.
fn filter(section: &Biquad, state: &mut SectionState, samples: &mut [f64]) {
    let [mut x1, mut x2, mut y1, mut y2] = *state;
    for sample in samples {
        let x0 = *sample;
        let y0 = section.b0 * x0 + section.b1 * x1 + section.b2 * x2 - section.a1 * y1 - section.a2 * y2;
        (x1, x2, y1, y2) = (x0, x1, y0, y1);
        *sample = y0;
    }
    // A tapped app can send NaN, which would otherwise circulate for ever.
    *state = [x1, x2, y1, y2].map(|value| if value.is_finite() && value.abs() > SILENCE { value } else { 0.0 });
}

#[cfg(test)]
mod tests {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;
    use std::f64::consts::TAU;

    use super::*;
    use crate::settings::{Band, FilterKind, FilterMode, Settings};

    const RATE: f64 = 48_000.0;

    fn settings(gain: f64) -> Settings {
        let band =
            |kind, mode, frequency| Band { kind, mode, slope: 2, frequency, q: 1.0, gain, mute: false, solo: false };
        Settings {
            left: vec![
                band(FilterKind::Bell, FilterMode::Rlc, 1_000.0),
                band(FilterKind::HighPass, FilterMode::Rlc, 30.0),
                band(FilterKind::HighShelf, FilterMode::Apo, 8_000.0),
            ],
            ..Settings::default()
        }
    }

    /// Counts allocations on each thread.
    struct CountingAllocator;

    thread_local! {
        static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    }

    unsafe impl GlobalAlloc for CountingAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            ALLOCATIONS.set(ALLOCATIONS.get() + 1);
            unsafe { System.alloc(layout) }
        }

        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            ALLOCATIONS.set(ALLOCATIONS.get() + 1);
            unsafe { System.dealloc(pointer, layout) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: CountingAllocator = CountingAllocator;

    fn processor(settings: &Settings, channels: usize) -> (Programs, Processor) {
        Processor::new(Program::new(settings, RATE, 2), RATE, channels)
    }

    /// Bells across the audible range, as a stack of them in one place would add up to an enormous boost.
    fn many_bands(count: usize) -> Settings {
        let band = |index| Band {
            kind: FilterKind::Bell,
            mode: FilterMode::Apo,
            slope: 1,
            frequency: 20.0 * 1_000f64.powf(index as f64 / count as f64),
            q: 2.0,
            gain: if index % 2 == 0 { 6.0 } else { -6.0 },
            mute: false,
            solo: false,
        };
        Settings { left: (0..count).map(band).collect(), ..Settings::default() }
    }

    fn sine(frequency: f64, frames: usize) -> Vec<f32> {
        (0..frames).flat_map(|i| [(0.1 * (TAU * frequency * i as f64 / RATE).sin()) as f32; 2]).collect()
    }

    fn run(processor: &mut Processor, input: &[f32], buffer: usize) -> Vec<f32> {
        let mut output = vec![0.0; input.len()];
        let meter = Meter::new();
        for (input, output) in input.chunks(buffer * 2).zip(output.chunks_mut(buffer * 2)) {
            processor.process(input, 2, output, 2, &meter);
        }
        output
    }

    fn rms(samples: &[f32]) -> f64 {
        (samples.iter().map(|sample| f64::from(*sample).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
    }

    #[test]
    fn processed_audio_matches_the_drawn_response() {
        let settings = settings(6.0);
        let program = Program::new(&settings, RATE, 2);
        for frequency in [40.0, 500.0, 1_000.0, 3_000.0, 12_000.0] {
            // An odd buffer size covers chunks that do not fill.
            let input = sine(frequency, 48_000);
            let output = run(&mut processor(&settings, 2).1, &input, 509);
            let measured = 20.0 * (rms(&output[48_000..]) / rms(&input[48_000..])).log10();
            let expected = program.response_decibels(0, frequency, RATE);
            assert!((measured - expected).abs() < 0.1, "{frequency} Hz: {measured} is not {expected}");
        }
    }

    #[test]
    fn flat_bands_leave_audio_untouched_after_the_fade() {
        let input = sine(440.0, 9_600);
        let settings = Settings { prevents_clipping: true, ..settings(0.0) };
        let flat =
            Settings { left: settings.left.into_iter().filter(|band| band.kind.has_gain()).collect(), ..settings };
        let output = run(&mut processor(&flat, 2).1, &input, 512);
        assert_eq!(input[4_800..], output[4_800..]);
    }

    #[test]
    fn changing_settings_does_not_click() {
        let input = sine(200.0, 48_000);
        let (mut programs, mut processor) = processor(&settings(-6.0), 2);
        let mut output = run(&mut processor, &input[..48_000], 512);
        programs.write(Program::new(&settings(12.0), RATE, 2));
        output.extend(run(&mut processor, &input[48_000..], 512));
        // A click would show as a jump much steeper than the sine wave itself.
        let steepest =
            |samples: &[f32]| samples.windows(3).fold(0.0, |jump: f32, window| jump.max((window[2] - window[0]).abs()));
        assert!(steepest(&output) < steepest(&output[72_000..]) * 1.5);
    }

    #[test]
    fn the_number_of_bands_can_change_without_clicks_or_allocations() {
        let input = sine(200.0, 24_000);
        let mut output = vec![0.0; input.len()];
        let meter = Meter::new();
        let (mut programs, mut processor) = processor(&many_bands(3), 2);
        let mut last = [0.0; 2];
        for count in [3, 200, 1, 90, 400] {
            let program = Program::new(&many_bands(count), RATE, 2);
            programs.write(program.clone());
            let before = ALLOCATIONS.get();
            for (input, output) in input.chunks(1_024).zip(output.chunks_mut(1_024)) {
                processor.process(input, 2, output, 2, &meter);
            }
            assert_eq!(ALLOCATIONS.get(), before, "{count} bands");
            let measured = 20.0 * (rms(&output[24_000..]) / rms(&input[24_000..])).log10();
            let expected = program.response_decibels(0, 200.0, RATE);
            assert!((measured - expected).abs() < 0.1, "{count} bands: {measured} is not {expected}");
            if count != 3 {
                assert!((output[0] - last[0]).abs() < 0.02, "{count} bands: {} to {}", last[0], output[0]);
            }
            last = [output[output.len() - 2], output[output.len() - 1]];
        }
    }

    #[test]
    fn recovers_from_invalid_samples() {
        let mut input = sine(1_000.0, 9_600);
        input[1_000] = f32::NAN;
        input[1_001] = f32::INFINITY;
        let output = run(&mut processor(&settings(6.0), 2).1, &input, 512);
        assert!(output[1_100..].iter().all(|sample| sample.is_finite()));
        assert!(rms(&output[9_600..]) > 0.05);
    }

    #[test]
    fn handles_mismatched_channel_counts() {
        let (_programs, mut processor) = processor(&Settings::default(), 2);
        let mut output = [9.0; 4 * 64];
        processor.process(&[0.5; 2 * 64], 2, &mut output, 4, &Meter::new());
        assert!(output.chunks(4).all(|frame| frame[2..] == [0.0, 0.0]));
        assert!(output[4 * 63] > 0.0);
    }

    #[test]
    #[ignore = "a benchmark: run with --release --ignored --nocapture"]
    fn speed() {
        let input = sine(1_000.0, 480_000);
        for count in [10, 32, 100, 300] {
            let mut processor = processor(&many_bands(count), 2).1;
            let start = std::time::Instant::now();
            run(&mut processor, &input, 512);
            println!("{count} bands: {:.2}% of a core at 48 kHz", start.elapsed().as_secs_f64() * 10.0);
        }
    }
}
