//! Streaming local Midi ASR. Loaded in a separate glibc process because the
//! core is static musl. No microphone, network or audio files are opened here.
use std::{
    ffi::{c_char, c_void as V, CString},
    io::{self, Read, Write},
    path::Path,
};
type P = *mut V;
#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: i32) -> P;
    fn dlsym(lib: P, name: *const c_char) -> P;
}
macro_rules! api {
 ($($name:ident($($arg:ty),*) -> $out:ty;)*) => {
 #[allow(non_snake_case)]
 struct Api { $($name:unsafe extern "C" fn($($arg),*)->$out,)* }
 impl Api {
 fn load()->Self {
 unsafe {
 dlopen(c"/system/vendor/quasar/libs/libiconv.so".as_ptr(),258);
 let lib=dlopen(c"/system/vendor/quasar/libs/libtflite.so".as_ptr(),258);

 assert!(!lib.is_null(),"TFLite unavailable");
 Self { $($name:{
 let addr=dlsym(lib,concat!(stringify!($name),"\0").as_ptr().cast());
 assert!(!addr.is_null(),stringify!($name));
 std::mem::transmute::<P,unsafe extern "C" fn($($arg),*)->$out>(addr)
 },)* }
 }
 }
 }
 }
}
api! {
 TfLiteModelCreate(*const u8,usize)->P;
 TfLiteInterpreterOptionsCreate()->P;
 TfLiteInterpreterCreateWithCustomResolver(P,P,P)->P;
 TfLiteCustomOpResolverCreate(*const c_char)->P;
 TfLiteAddCustomOpsRegistrators(P)->();
 TfLiteInterpreterAllocateTensors(P)->i32;
 TfLiteInterpreterGetInputTensor(P,i32)->P;
 TfLiteInterpreterGetOutputTensor(P,i32)->P;
 TfLiteTensorCopyFromBuffer(P,*const V,usize)->i32;
 TfLiteTensorCopyToBuffer(P,P,usize)->i32;
 TfLiteInterpreterInvoke(P)->i32;
}
struct Graph<'a>(&'a Api, P);
impl<'a> Graph<'a> {
    fn load(api: &'a Api, dir: &Path, name: &str) -> Self {
        let path = CString::new(
            dir.join(format!("{name}_fp32_opt_pc.tflite"))
                .as_os_str()
                .as_encoded_bytes(),
        )
        .unwrap();
        unsafe {
            let data = std::fs::read(path.to_str().unwrap()).unwrap().leak();
            let model = (api.TfLiteModelCreate)(data.as_ptr(), data.len());
            assert!(!model.is_null(), "missing {name}");
            let options = (api.TfLiteInterpreterOptionsCreate)();
            (api.TfLiteAddCustomOpsRegistrators)(options);
            let resolver = (api.TfLiteCustomOpResolverCreate)(c"FULL".as_ptr());
            assert!(!resolver.is_null());
            let it = (api.TfLiteInterpreterCreateWithCustomResolver)(model, resolver, options);
            assert!(!it.is_null(), "unsupported {name}");
            assert_eq!((api.TfLiteInterpreterAllocateTensors)(it), 0);
            Self(api, it)
        }
    }
    fn input<T: Copy>(&self, n: i32, data: &[T]) {
        unsafe {
            let t = (self.0.TfLiteInterpreterGetInputTensor)(self.1, n);
            assert!(!t.is_null());
            assert_eq!(
                (self.0.TfLiteTensorCopyFromBuffer)(
                    t,
                    data.as_ptr().cast(),
                    std::mem::size_of_val(data)
                ),
                0
            );
        }
    }
    fn output(&self, n: i32, data: &mut [f32]) {
        unsafe {
            let t = (self.0.TfLiteInterpreterGetOutputTensor)(self.1, n);
            assert!(!t.is_null());
            assert_eq!(
                (self.0.TfLiteTensorCopyToBuffer)(
                    t,
                    data.as_mut_ptr().cast(),
                    std::mem::size_of_val(data)
                ),
                0
            );
        }
    }
    fn run(&self) {
        unsafe { assert_eq!((self.0.TfLiteInterpreterInvoke)(self.1), 0) }
    }
}

// 20 ms frames, 10 ms hop, 512 point FFT, 80 triangular log-Mel filters.
fn features(pcm: &[f32]) -> Vec<f32> {
    use std::f32::consts::PI;
    let window: Vec<_> = (0..320)
        .map(|i| 0.54 - 0.46 * (2. * PI * i as f32 / 319.).cos())
        .collect();
    let tw: Vec<_> = (0..256)
        .map(|i| (-2. * PI * i as f32 / 512.).sin_cos())
        .collect();
    let mel = |f: f32| (1. + f / 700.).ln();
    let filters: Vec<_> = (0..256)
        .map(|i| mel(i as f32 * 31.25) * 81. / mel(8000.))
        .collect();
    let mut out = vec![];
    for frame in pcm.windows(320).step_by(160) {
        let avg = frame.iter().sum::<f32>() / 320.;
        let mut x = [(0f32, 0f32); 512];
        for i in 0usize..320 {
            let v = frame[i] - avg - 0.97 * (frame[i.saturating_sub(1)] - avg);
            x[i.reverse_bits() >> (usize::BITS - 9)].0 = v * window[i];
        }
        for k in 0..9 {
            let n = 1 << k;
            for block in x.chunks_exact_mut(n * 2) {
                for i in 0..n {
                    let (a, b) = block[i];
                    let (c, d) = block[i + n];
                    let (sn, cs) = tw[i * 256 / n];
                    let (u, v) = (c * cs - d * sn, c * sn + d * cs);
                    block[i] = (a + u, b + v);
                    block[i + n] = (a - u, b - v);
                }
            }
        }
        let mut bands = [0f32; 82];
        for (&(a, b), &pos) in x.iter().zip(&filters) {
            let j = pos as usize;
            let p = a * a + b * b;
            bands[j] += p * (1. - pos.fract());
            bands[j + 1] += p * pos.fract();
        }
        out.extend(bands[1..81].iter().map(|v| v.max(f32::EPSILON).ln()));
    }
    out
}
mod rnnt_models;

// The encoder consumes 52 frames with 12 frames of lookahead, and
// advances by 40. The final feature frame needs 320 samples, not 160.
const WINDOW: usize = 51 * 160 + 320;
const STEP: usize = 40 * 160;
const MAX_SAMPLES: usize = 160_000;

fn main() {
    let streaming = std::env::args().nth(1).as_deref() == Some("--stream");
    let Some(dir) = rnnt_models::installed() else {
        return;
    };
    let dict = std::fs::read_to_string(dir.join("subword_dict.txt")).unwrap();
    let words: Vec<_> = dict
        .lines()
        .filter_map(|s| s.split_whitespace().next())
        .collect();
    let api = Api::load();

    let dec = Graph::load(&api, &dir, "decoder");
    let joint = Graph::load(&api, &dir, "joint");
    let enc = Graph::load(&api, &dir, "encoder");
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    loop {
        // Only immutable weights and interpreter allocations survive a turn.
        let mut pcm = Vec::<f32>::new();
        let mut rng = 1u32;
        let mut dither = |x: f32| {
            rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
            x + ((rng >> 16) as f32 * (1.0 / 32768.) - 1.) * 8.
        };
        pcm.resize(3200, 0.);
        let mut pos = 0i32;
        let mut received = 0usize;
        let mut kv = vec![0f32; 409600];
        let mut state = [0f32; 768];
        let mut prediction = [0f32; 512];
        let mut logits = [0f32; 1004];
        let mut text = String::new();
        // The dictionary follows four service symbols. Blank is index 1003.
        assert_eq!(words.len(), 999);
        let mut token = 1i32;
        let mut update = true;
        loop {
            let mut bytes = vec![];
            let end = if streaming {
                let mut header = [0; 4];
                if input.read_exact(&mut header).is_err() {
                    return;
                }
                let n = u32::from_le_bytes(header) as usize;
                if n > MAX_SAMPLES - received {
                    return;
                }
                received += n;
                bytes.resize(n * 2, 0);
                if input.read_exact(&mut bytes).is_err() {
                    return;
                }
                n == 0
            } else {
                input
                    .by_ref()
                    .take((MAX_SAMPLES * 2) as u64)
                    .read_to_end(&mut bytes)
                    .unwrap();
                true
            };
            pcm.extend(
                bytes
                    .chunks_exact(2)
                    .map(|b| dither(i16::from_le_bytes([b[0], b[1]]) as f32)),
            );
            if end {
                pcm.extend([0.; 6400]);
            }
            let mut used = 0;
            while pcm.len() - used >= WINDOW {
                let frame = features(&pcm[used..used + WINDOW]);
                enc.input(0, &[pos]);
                enc.input(1, &frame);
                enc.input(2, &kv);
                enc.run();
                enc.output(1, &mut kv);
                let mut hidden = [0f32; 5120];
                enc.output(0, &mut hidden);
                for h in hidden.chunks_exact(512) {
                    for _ in 0..4 {
                        if update {
                            dec.input(0, &[token]);
                            dec.input(1, &state);
                            dec.run();
                            dec.output(0, &mut prediction);
                            dec.output(1, &mut state);
                            update = false;
                        }
                        joint.input(0, &prediction);
                        joint.input(1, h);
                        joint.run();
                        joint.output(0, &mut logits);
                        let id = logits
                            .iter()
                            .enumerate()
                            .max_by(|a, b| a.1.total_cmp(b.1))
                            .unwrap()
                            .0;

                        if !(4..=1002).contains(&id) {
                            break;
                        }
                        token = id as i32;
                        update = true;
                        if let Some(word) = words.get(id - 4) {
                            text.push_str(word);
                        }
                    }
                }

                pos += 1;
                used += STEP;
            }
            pcm.drain(..used);
            if end {
                break;
            }
        }
        let text = text.replace('▁', " ");
        if writeln!(output, "{}", text.trim())
            .and_then(|_| output.flush())
            .is_err()
            || !streaming
        {
            return;
        }
    }
}
