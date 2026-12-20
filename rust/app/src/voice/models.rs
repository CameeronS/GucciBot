//! Downloads the speech models, once, and only uses a file that is exactly the expected one. A file that's there
//! is complete, because it only gets its real name after the check. So when a model changes, change the name of
//! its folder too.

use std::{
    cell::Cell,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use futures_util::{StreamExt, TryStreamExt, stream};
use sha2::{Digest, Sha256};

use super::Progress;

struct File {
    url: String,
    to: PathBuf,
    size: u64,
    sha256: &'static str,
}

const PHONON: &str = "https://huggingface.co/gradium/phonon-31m-en/resolve/92741c5b07d085ff840e26fea8ce43110b87852f";
const PHONON_FILES: &[(&str, u64, &str)] = &[
    ("config.json", 4_634, "b5d0f88353638370d94035b7d73d7d6577c0554d78f8d7ecfd40490aae39ae85"),
    ("tokenizer.json", 277_967, "691a00068fa7b989f2f3e5ae5daa2d1a5bb319f2d5360deafcfb19a8bb6e7936"),
    ("model.q8.gguf", 64_512_352, "a7d9aad2cd6dc66473f24a08bc6d2939030ef4d751ef82349361fbef3272dbae"),
];
const VOICES: &str = "https://huggingface.co/gradium/phonon-voices/resolve/48cc4f312168a83651a71485b58640f09ad4bc36/voices";
const VOICE_SIZE: u64 = 256_136;

/// Phonon and all its voices, 75 MB together. Returns their folder.
pub fn voice(models: &Path, progress: &dyn Fn(f64)) -> Result<PathBuf, String> {
    let folder = models.join("phonon-31m-en");
    let phonon = PHONON_FILES.iter().map(|(name, size, sha256)| File {
        url: format!("{PHONON}/{name}"),
        to: folder.join(name),
        size: *size,
        sha256,
    });
    let voices = VOICE_FILES.iter().map(|(name, id, sha256)| File {
        url: format!("{VOICES}/{id}.safetensors"),
        to: folder.join(format!("voices/{name}.safetensors")),
        size: VOICE_SIZE,
        sha256,
    });
    get(phonon.chain(voices).collect(), &|it| progress(it.part))?;
    Ok(folder)
}

/// The weights of Silero's voice detection.
#[cfg(any(windows, test))]
pub fn silero(models: &Path) -> Result<PathBuf, String> {
    let silero = models.join("silero-6.2.1.onnx");
    let file = File {
        url: "https://raw.githubusercontent.com/snakers4/silero-vad/7e30209a3e901f9842f81b225f3e93d8199902b1/src/silero_vad/data/silero_vad_16k_op15.onnx".into(),
        to: silero.clone(),
        size: 1_289_603,
        sha256: "7ed98ddbad84ccac4cd0aeb3099049280713df825c610a8ed34543318f1b2c49",
    };
    get(vec![file], &|_| ())?;
    Ok(silero)
}

/// A model that comes as a .tar.bz2 with one folder in it.
#[cfg(any(windows, test))]
pub struct Archive {
    /// What its folder in `models` is called.
    pub folder: &'static str,
    pub url: String,
    pub size: u64,
    /// How much room it takes once unpacked.
    pub unpacked: u64,
    pub sha256: &'static str,
}

/// Parakeet TDT 0.6B v3 for sherpa-onnx.
#[cfg(any(windows, all(test, feature = "sherpa")))]
pub fn parakeet() -> Archive {
    Archive {
        folder: "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8",
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2".into(),
        size: 488_251_891,
        unpacked: 671_729_704,
        sha256: "a2bc508667e1016024d4a335627c1f3d866a0b9e70a2279fed299b18e756e3d1",
    }
}

/// The folder of the Parakeet that `parakeet` replaces.
#[cfg(any(windows, test))]
pub const OLD_PARAKEET: &str = "sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8";

/// Whether the archive's folder is there and complete.
#[cfg(any(windows, test))]
pub fn is_ready(models: &Path, archive: &Archive) -> bool {
    models.join(archive.folder).exists() && !packed(models, archive).exists()
}

/// The archive's folder, after downloading and unpacking it when it isn't ready yet. When the disk is too full
/// for it, says so without downloading anything.
#[cfg(any(windows, test))]
pub fn unpacked(models: &Path, archive: &Archive, progress: &dyn Fn(Progress)) -> Result<PathBuf, String> {
    let (folder, packed) = (models.join(archive.folder), packed(models, archive));
    if is_ready(models, archive) {
        return Ok(folder);
    }
    fs::create_dir_all(models).map_err(not_saved)?;
    // It's still there when unpacking was broken off.
    let download = if packed.exists() { 0 } else { archive.size };
    has_room(models, download + archive.unpacked)?;
    let file = File { url: archive.url.clone(), to: packed.clone(), size: archive.size, sha256: archive.sha256 };
    get(vec![file], progress)?;
    unpack(&packed, &folder).map_err(not_saved)?;
    Ok(folder)
}

/// Where the archive itself goes. Not with `with_extension`, which takes everything after the dot in "0.6b".
#[cfg(any(windows, test))]
fn packed(models: &Path, archive: &Archive) -> PathBuf {
    models.join(format!("{}.tar.bz2", archive.folder))
}

#[cfg(windows)]
fn has_room(folder: &Path, needed: u64) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let name: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    let is_known = unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) } != 0;
    if is_known && free < needed {
        let gigabytes = (needed as f64 / 1e8).ceil() / 10.0;
        return Err(format!(
            "I need about {gigabytes} GB free on your disk to get speech recognition ready. Make some room, then try again."
        ));
    }
    Ok(())
}

#[cfg(all(test, not(windows)))]
fn has_room(_: &Path, _: u64) -> Result<(), String> {
    Ok(())
}

/// Gives back what's loaded already, or loads it. Only one load runs at a time, and one that failed can be
/// tried again.
pub fn once<T: ?Sized>(loaded: &Mutex<Option<Arc<T>>>, load: impl FnOnce() -> Result<Arc<T>, String>) -> Result<Arc<T>, String> {
    let mut loaded = loaded.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(it) = &*loaded {
        return Ok(it.clone());
    }
    Ok(loaded.insert(load()?).clone())
}

fn get(mut files: Vec<File>, progress: &dyn Fn(Progress)) -> Result<(), String> {
    files.retain(|file| !file.to.exists());
    if files.is_empty() {
        return Ok(());
    }
    let (total, done) = (files.iter().map(|it| it.size).sum::<u64>(), Cell::new(0));
    let got = |size: usize| {
        done.set(done.get() + size as u64);
        progress(Progress { part: (done.get() as f64 / total as f64).min(1.0), bytes: Some(total) });
    };
    let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(30));
    let http = http.build().map_err(not_downloaded)?;
    let each = stream::iter(&files).map(|file| download(&http, file, &got)).buffer_unordered(6).try_collect();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(not_downloaded)?;
    runtime.block_on(each)
}

async fn download(http: &reqwest::Client, file: &File, got: &dyn Fn(usize)) -> Result<(), String> {
    let part = Part(file.to.with_added_extension("part"));
    let part = &part.0;
    fs::create_dir_all(file.to.parent().unwrap()).map_err(not_saved)?;
    let mut answer = http.get(&file.url).send().await.and_then(|it| it.error_for_status()).map_err(not_downloaded)?;
    let (mut saved, mut hash) = (fs::File::create(part).map_err(not_saved)?, Sha256::new());
    while let Some(chunk) = answer.chunk().await.map_err(not_downloaded)? {
        saved.write_all(&chunk).map_err(not_saved)?;
        hash.update(&chunk);
        got(chunk.len());
    }
    saved.sync_all().map_err(not_saved)?;
    drop(saved);
    if hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect::<String>() != file.sha256 {
        return Err("The voice download didn't match what I expected, so I didn't use it.".into());
    }
    fs::rename(part, &file.to).map_err(not_saved)
}

/// A download that isn't done. Whatever stops it, even giving up on it halfway, deletes what it got so far, so a
/// broken one doesn't stay on the disk.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        _ = fs::remove_file(&self.0);
    }
}

/// Takes the files out of an archive's only folder, without the recordings to try them on, and then deletes it.
#[cfg(any(windows, test))]
fn unpack(archive: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    let file = std::io::BufReader::new(fs::File::open(archive)?);
    for entry in tar::Archive::new(bzip2::bufread::BzDecoder::new(file)).entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        let depth = path.components().filter(|it| matches!(it, std::path::Component::Normal(_))).count();
        if entry.header().entry_type().is_file() && depth == 2 {
            entry.unpack(to.join(path.file_name().unwrap_or_default()))?;
        }
    }
    fs::remove_file(archive)
}

fn not_downloaded<E>(_: E) -> String {
    "I couldn't download what I need to hear and talk. Check your internet connection, then try again.".into()
}

fn not_saved(error: std::io::Error) -> String {
    format!("I couldn't save what I need to hear and talk: {error}")
}

/// The voices `guccibot_core::voices` lists, as the makers name their files.
const VOICE_FILES: &[(&str, &str, &str)] = &[
    ("Alfie", "X6NceqF285Gr04gb", "4de75497fff3030168e8aa6dca23ffeb332b1bc8c25d0bf3507ceadac953ae9c"),
    ("Azgorath", "dGyGDKo2osj7h3s7", "83900e020c14946426614c6553c5a138ba6277e1aaa69832223bd0f0f8b73893"),
    ("Brooklyn", "D6COLz20Hw7uh3UK", "b7bf782fc1bc8b4f6200becee34d2b40f97a11bdcea0d0385e0880a3d70fda8f"),
    ("Bryony", "gfP44RlHwr2kEwk7", "bcc207a73b7885e45b49ab633d3377a10158292e3a7cef9cd6764ad107f1cb9b"),
    ("Captain Silas Blackwater", "xPDpsV3F592srkjA", "a09f615b0084980ebc4076d71550bf73ccd8d4df076bbbee4a9beb523a1379d9"),
    ("Delia", "nGzMHMPAWGaJFHOo", "a0c3dcb91b2247eca56536be9ae8e8becc1c807b1136c5fe101552d6a155b24a"),
    ("Easton", "LMDIYE0Oa377Qh6Z", "45c582673cb20edb04ddcca2b5a8865ddfb0a82599efadb269021e87d20fbdd4"),
    ("Edwin", "zUCxzrOrugTSis03", "ff1d0735b8b45710462b1d1f846da040f970c6eb62c7c2f36dbfb8e5bde74f1e"),
    ("Elodie-Rose", "y9bQqIDnyxwqK01t", "21eade9d83b2e66b9364e1b6cd999a3a6704c000a71f27f34e05ace5cdfd58bb"),
    ("Everly", "vjFyp2BcCyTlUmYb", "958ea94da14f46dd48c7f64adac11ed2ad2aa45f7ccd165dfebab5272664402e"),
    ("Fairy Godmother", "QXNr0SvkukLB4wPq", "f390c09f5e279c0f2171995a534b92f5ca5c83443906879da68fc27445f89d89"),
    ("Fennick the Young Elf", "cXoIXJ2llS8S0WOW", "a05944e4c69d61d10d66f689175ba0b081930df2d77b22f04d00ac40d3d69ecb"),
    ("Freya", "GgfEkEJtxZR7gnpy", "eb3cd47418349e618408c16bea7153988b3ad04b41a6033039dd474a9a4dcd23"),
    ("Grub the Ogre", "cYtsRSxV5q9IMehn", "b30fa847686ec1eb6be8c5bea4b6a5c5076ea66c3ff053cf98210a155d8aad1e"),
    ("Hadley", "bXwrkHhURL1VFJdG", "a879938aa9a2df0a8220bdadef88137929f71e887bd91e7db205bd5fa11661d2"),
    ("Harper", "4SZHfMpw-p46Ywgs", "6b3da6e2d796a20c51af892c482bd6509fb88267a221aff83c870843dee2a123"),
    ("Hugh", "YyKcxPG7iIgS3jsK", "3169d74b47a54d1eb15e4c243f56393abe9fe90c7e1c308ecf96ee67618b152a"),
    ("Imogen", "gDT1nz7Ie36ZhL-C", "1980ab3c35fa98a25b5f3b5e643fd852e14ca8a12a4a26b06aaf1abf2a8c68b1"),
    ("Juniper", "NIWIOv5vTi5eRMj8", "444378eb06b7c492b86e8fc7d13e4db1a3c0cf3e68891a960bf6f0a41a13ef35"),
    ("Lottie", "m9MxpY6IUGXtWp76", "a906ebf17e43fded12b3d6bd077abb2df33bc86eff51c1beeb82e5d416527db3"),
    ("Maeve", "6PWnV0Nq4wu7RVBT", "56494ee67d533ad227ff0dfd0b1c13ff5aa91f1ad6e596e66c2986ba3005e844"),
    ("Marlowe", "Bla6SbVMczYnOhfK", "f739e8c4c76ee7f92e7c94a82002748c8cd22e99582ac49f7b9b94cd63786e18"),
    ("Master Aldric", "gSgG5Tor0GPEnqzC", "a83430cc022b85c83753f859f9e44f406651646dab994fced8ef7a9a88005971"),
    ("Micah", "40QrMVgAxFiUnP9f", "0de1098d1051686a138d068e83ff09deb5053328bc74ec9541a1fdb90bfc24da"),
    ("Miles", "d9XCyhjo4JhkHF1d", "eab20e4f159b48cfbc01b1885804e24f681f80e7a64f909182763a4e3361bee8"),
    ("Morwenna of the Deep", "nOykTmcH9ydsGGIc", "2ff2db91e70648623df8d42c0dcd7c336b2f14cb4362d602a20f292a4d862154"),
    ("Old Mortlake", "lX3LavMNdlIbgEHH", "d3f9429205e5906dcd3c78edaf7c9d5148c7e389e34c82c86f72f154adb5d923"),
    ("Pippa", "uem82D50GRv2Dwma", "d41a8f01d6e33450f1ce062d332914da10beee99e585dab531750706f187c48a"),
    ("Preston", "qIxlZ7Ei8KvWlyQH", "6e04b84d3ae8751b22bca0a4f63936f9cb648f4f2182b2d0788071ea1c0b68a1"),
    ("Reuben", "CF0NgaMwHMMrHZn0", "dc537478eaadc1a5257fcda2e3501ab81e14c111a5d95a5838f350db2afd0f1a"),
    ("Russell", "_6Aslh2DxfmnRLmP", "beae9e4030efce0a935fcb0f807dc0784d598bcaa87ad4aacb047436b1eaa411"),
    ("Sir Bramwell", "y2eiKxtQo2B67deU", "b3cea6789aeb58822af16ba08c4e5105d7febb840dcb67b47f426c19d1a8f209"),
    ("Spencer", "JOW0vchyswkQUMDS", "cc9ac1107b0ffce282374a19beb7bfa95847724e6b7afbac991b4ae4277d5e6d"),
    ("Sterling", "6MFfc37kq0sBjBjy", "0447c106505097813fd0101518973934e288341b187adbfb2d0bf9b4c9a0c02e"),
    ("Teddy", "Zn7g6NxLqXlJb7Qi", "baea0ea9506f3237a5ebfc61afb7c72dbd189c5603b199ef42fbb00dbda379e0"),
    ("The Snow Queen", "NIWoEurJHMJjyUTe", "bc8a8fcb95bb4f32d2d4376aa69d81b186b3ba2f8e9b6cb6a403b2b194590e85"),
    ("The Thing Under the Stairs", "GXaSqMEmOg12OIYb", "bfa37bac98aefbb9de80f792c47d01a0f9e3b94e73776169040c249c8b722759"),
    ("Tilly", "4rdlkbxRv4m3UQTW", "1825368996affd46d115dc77a8e3b0b07dbc375e86109f8e3db44897d842c079"),
    ("Toby", "dME3IWyZBvmh1n1q", "09ab315c7f4b72b4d71e66cb756184cedfb1f14d222d096e115bf95bfe7b29dc"),
    ("Trevor", "0zLApsZfVLLNaEGl", "dc1341c8937af5534e6bbcc5c0fc5e7c10312229b59061228074f93683fe2261"),
    ("Vyrmathrax the Ancient", "xO8xQo3BrB8FuI6J", "63ab4b15427844a804480a1603774262e8903dee33cb279e2749860dbfaedd10"),
    ("Zoey", "NbpkqMVS3CJeq2j8", "97c7f8c253413574406ab80dd23f49c3ebb2517163b00a9bf86b9c4cf43e7e23"),
];

#[cfg(test)]
pub mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    use axum::{
        Router,
        body::Body,
        http::{StatusCode, Uri, header::CONTENT_LENGTH},
        response::{IntoResponse, Response},
    };

    use super::*;

    const HELLO: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

    /// Answers every request on this computer with what `answer` makes of its path. Returns its address.
    pub fn serve<A: Future<Output = Response> + Send + 'static>(
        answer: impl Fn(String) -> A + Clone + Send + Sync + 'static,
    ) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let app = Router::new().fallback(move |uri: Uri| answer(uri.path().to_owned()));
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            runtime.block_on(async { axum::serve(tokio::net::TcpListener::from_std(listener).unwrap(), app).await.unwrap() });
        });
        address
    }

    /// Promises `size` bytes, but stops after the first few.
    pub fn broken_off(start: Vec<u8>, size: usize) -> Response {
        let start = stream::iter([Ok(start), Err(std::io::Error::other("gone"))]);
        Response::builder().header(CONTENT_LENGTH, size).body(Body::from_stream(start)).unwrap()
    }

    /// A .tar.bz2 with these files, by their paths in it, and what's in them.
    pub fn tar_bz2(files: &[(&str, &str)]) -> Vec<u8> {
        let mut tar = tar::Builder::new(bzip2::write::BzEncoder::new(vec![], bzip2::Compression::fast()));
        for (path, text) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(text.len() as u64);
            tar.append_data(&mut header, path, text.as_bytes()).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    /// Answers `/right` with "hello", `/wrong` with something else, and `/short` with less than it promised.
    fn hello() -> (String, Arc<AtomicUsize>) {
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let address = serve(move |path| {
            let count = count.clone();
            async move {
                match path.as_str() {
                    "/right" => {
                        count.fetch_add(1, Relaxed);
                        "hello".into_response()
                    }
                    "/wrong" => "jello".into_response(),
                    "/short" => broken_off(b"he".to_vec(), 5),
                    _ => StatusCode::NOT_FOUND.into_response(),
                }
            }
        });
        (address, asked)
    }

    fn files(folder: &Path, urls: &[String]) -> Vec<File> {
        let file = |(at, url): (usize, &String)| File {
            url: url.clone(),
            to: folder.join(format!("in/{at}.bin")),
            size: 5,
            sha256: HELLO,
        };
        urls.iter().enumerate().map(file).collect()
    }

    pub fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder).unwrap().map(|it| it.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn downloads_what_is_missing_and_says_how_far_it_is() {
        let (folder, (address, asked)) = (tempfile::tempdir().unwrap(), hello());
        let seen = Cell::new(0.0);
        let urls = [format!("{address}/right"), format!("{address}/right")];
        let progress = |Progress { part, bytes }| {
            assert!(part > seen.get() && part <= 1.0 && bytes == Some(10));
            seen.set(part);
        };
        get(files(folder.path(), &urls), &progress).unwrap();
        assert_eq!((seen.get(), asked.load(Relaxed)), (1.0, 2));
        assert_eq!(fs::read(folder.path().join("in/1.bin")).unwrap(), b"hello");
        fs::remove_file(folder.path().join("in/0.bin")).unwrap();
        get(files(folder.path(), &urls), &|_| {}).unwrap();
        assert_eq!((names(&folder.path().join("in")), asked.load(Relaxed)), (vec!["0.bin".into(), "1.bin".into()], 3));
        get(files(folder.path(), &urls), &|_| panic!("nothing is left to download")).unwrap();
    }

    #[test]
    fn a_wrong_or_broken_off_download_never_counts() {
        let (folder, (address, _)) = (tempfile::tempdir().unwrap(), hello());
        let try_one = |path: &str| get(files(folder.path(), &[format!("{address}{path}")]), &|_| {});
        assert_eq!(try_one("/wrong").unwrap_err(), "The voice download didn't match what I expected, so I didn't use it.");
        assert!(names(&folder.path().join("in")).is_empty());
        for path in ["/short", "/missing"] {
            assert!(try_one(path).unwrap_err().starts_with("I couldn't download"), "{path}");
            assert!(names(&folder.path().join("in")).is_empty(), "{path}");
        }
        try_one("/right").unwrap();
        assert_eq!(names(&folder.path().join("in")), ["0.bin"]);
    }

    #[test]
    fn unpacks_only_the_model_and_again_when_broken_off() {
        let folder = tempfile::tempdir().unwrap();
        let (archive, to) = (folder.path().join("model.tar.bz2"), folder.path().join("model"));
        let packed = tar_bz2(&[("./model/tokens.txt", "a b c"), ("./model/test_wavs/0.wav", "sound")]);
        fs::write(&archive, &packed[..packed.len() / 2]).unwrap();
        unpack(&archive, &to).unwrap_err();
        assert!(archive.exists());
        fs::write(&archive, &packed).unwrap();
        unpack(&archive, &to).unwrap();
        assert_eq!(names(folder.path()), ["model"]);
        assert_eq!(names(&to), ["tokens.txt"]);
    }

    #[test]
    fn loads_once_but_tries_again_after_a_problem() {
        let loaded = Mutex::new(None);
        assert_eq!(once(&loaded, || Err::<Arc<str>, _>("no".into())), Err("no".into()));
        assert_eq!(once(&loaded, || Ok(Arc::from("yes"))), Ok(Arc::from("yes")));
        assert_eq!(once(&loaded, || panic!("it's loaded already")), Ok(Arc::from("yes")));
    }

    #[test]
    fn has_every_voice_the_bots_can_choose() {
        let mut names: Vec<_> = guccibot_core::voices::all().collect();
        names.sort();
        assert!(VOICE_FILES.iter().map(|(name, ..)| *name).eq(names));
    }
}
