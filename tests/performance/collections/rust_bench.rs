use std::hint::black_box;
use std::time::Instant;

const REPETITIONS: u32 = 2000;

fn comprehend(input: &[u64]) -> Vec<u64> {
    input.iter().copied().filter(|x| x % 2 == 0).map(|x| x * 3 + 1).collect()
}

fn manual_for(input: &[u64]) -> Vec<u64> {
    let mut result = Vec::new();
    for &x in input {
        if x % 2 == 0 {
            result.push(x * 3 + 1);
        }
    }
    result
}

fn fold(input: &[u64]) -> u64 {
    let mut sum = 0;
    for &x in input {
        if x % 2 == 0 {
            sum += x * 3 + 1;
        }
    }
    sum
}

fn measure<T>(name: &str, input: &[u64], expected: &T, work: fn(&[u64]) -> T)
where
    T: std::fmt::Debug + PartialEq,
{
    let mut samples = [0.0; 7];
    for trial in 0..=samples.len() {
        let started = Instant::now();
        for _ in 0..REPETITIONS {
            black_box(work(black_box(input)));
        }
        let elapsed = started.elapsed();
        assert_eq!(&work(input), expected);
        if trial > 0 {
            samples[trial - 1] = elapsed.as_nanos() as f64 / f64::from(REPETITIONS);
        }
    }
    samples.sort_by(f64::total_cmp);
    let count = input.len();
    println!("{name},{count},{:.2},{:.2},{:.2},{:.2}",
        samples[3], samples[3] / count as f64, samples[0], samples[6]);
}

fn main() {
    println!("case,units,median_ns,ns_per_unit,min_ns,max_ns");
    for count in [512, 2048, 8192] {
        let input: Vec<_> = (0..count).collect();
        let expected: Vec<_> = (0..count).step_by(2).map(|x| x * 3 + 1).collect();
        measure("comprehend", &input, &expected, comprehend);
        measure("manual_for", &input, &expected, manual_for);
        measure("fold", &input, &expected.iter().sum(), fold);
    }
}
