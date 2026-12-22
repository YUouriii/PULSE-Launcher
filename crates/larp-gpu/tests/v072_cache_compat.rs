//! Release guard for v0.7.2 (eeb86ae). Run after building larp with the release DXC.
//! Set VODKA_SHADER_REPLACE_DIR to check a staged package instead of the build tree.
//! Before building, use `-- --skip shipped_replacements` to check just the source invariants.
//! A new executable still changes the manifest identity. These checks guard the
//! formats and key inputs, not actual driver acceptance or a warm launch.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

include!("../src/retired_shaders.rs");

const SHADER: &str = include_str!("../src/shader_cache.rs");
const MANIFEST: &str = include_str!("../src/pipeline/manifest.rs");
const BLOBS: &str = include_str!("../src/pipeline/blobs.rs");
const CREATED: &str = include_str!("../src/pipeline/created.rs");
const SAMPLERS: &str = include_str!("../src/pipeline/samplers.rs");
const MAKE: &str = include_str!("../src/pipeline/make.rs");
const HOST: &str = include_str!("../src/pipeline/host.rs");

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
}

#[test]
fn disk_formats() {
    for (source, declaration) in [
        (SHADER, r#"const MAGIC: &[u8; 4] = b"VSH5";"#),
        (SHADER, "CacheKey::for_version(id, 2, &input)"),
        (
            MANIFEST,
            r#"const FILE_PREFIX: &str = "warm-manifest-v2-";"#,
        ),
        (MANIFEST, r#"const MAGIC: &[u8; 8] = b"VICMAN02";"#),
        (MANIFEST, r#"const VERSION: &[u8] = b"warm-manifest-v2";"#),
        (MANIFEST, "const IDENTITY: usize = 32;"),
        (MANIFEST, "const HEADER: usize = MAGIC.len() + IDENTITY;"),
        (MANIFEST, "const RECORD: usize = 32;"),
        (BLOBS, r#"const TAG: &[u8; 8] = b"VICBLOB1";"#),
        (BLOBS, "const HEADER: usize = 8 + 8 + 16;"),
        (CREATED, r#"const TAG: &[u8; 8] = b"VICPSOS1";"#),
        (CREATED, r#"const SHADERS_TAG: &[u8; 8] = b"VICPSHD1";"#),
        (
            CREATED,
            r#"const STAGES: [&str; 8] = ["vertex", "pixel", "domain", "hull", "geometry", "compute", "amplification", "mesh"];"#,
        ),
        (SAMPLERS, "const GENERATION: u32 = 1;"),
        (
            HOST,
            "Version: windows::Win32::Graphics::Direct3D12::D3D_ROOT_SIGNATURE_VERSION_1_1,",
        ),
    ] {
        assert!(
            source.lines().any(|line| line.trim() == declaration),
            "changed v0.7.2 declaration: {declaration}"
        );
    }
    let key = larp_pipeline::CacheKey::for_version("shader.dxil", 2, b"v072");
    assert_eq!(
        key.to_hex(),
        "0c0ea0fe3bb6cd93cb1ae92edfbc83b044a9e31106b0912894c3b327ae465a83"
    );
}

// Conservative source snapshots. Normalize checkout line endings and frame
// inputs separately so moving bytes from one input to the next is visible.
fn pin(label: &str, inputs: impl IntoIterator<Item = impl AsRef<str>>, expected: &str) {
    let mut hash = blake3::Hasher::new();
    for input in inputs {
        let text = input.as_ref().replace("\r\n", "\n");
        hash.update(&(text.len() as u64).to_le_bytes());
        hash.update(text.as_bytes());
    }
    let actual = hash.finalize().to_hex();
    assert_eq!(actual.as_str(), expected, "{label} changed since v0.7.2");
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            paths.extend(files(&entry.path()));
        } else {
            paths.push(entry.path());
        }
    }
    paths.sort();
    paths
}

#[test]
fn translation_inputs() {
    // build() hashes both the translator and shader_cache.rs itself.
    pin(
        "translator",
        larp_shader::sources().iter().copied().chain([SHADER]),
        "91c61d406f7aa69b0c6b6ecf53870ba6a56bb9f1a41caef943cd19cb4bf52b99",
    );
    // Per-program rules are deliberately excluded from sources().
    let src = repo().join("crates/larp-shader/src/emit");
    let rules = files(&src.join("by_hash"))
        .into_iter()
        .filter(|path| {
            path.extension().is_some_and(|e| e == "rs")
                && !path.ends_with("reflection_tests.rs")
                && !path.ends_with("sun_tile_tests.rs")
        })
        .chain([src.join("sites/table.rs")])
        .map(|path| fs::read_to_string(path).unwrap());
    pin(
        "per-program rules",
        rules,
        "3f634a3542e09167117210589aff25d0a930bef6585c027e3b74e6f49d0d367c",
    );
}

// The private key builders have no single version number. Limit the snapshots
// to the relevant sections so e.g. changing the worker queue stays possible.
fn section<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    let from = source
        .find(start)
        .unwrap_or_else(|| panic!("missing {start}"));
    source[from..]
        .split_once(end)
        .unwrap_or_else(|| panic!("missing {end} after {start}"))
        .0
        .trim_end_matches('\r')
}

#[test]
fn pipeline_keys() {
    // 16x anisotropic filtering (`LARP_ANISO_16`, on by default) moved three of
    // these: the identity names it, `build` raises the static samplers it is
    // for, and `samplers.rs` lists their 16x forms after the title's 27. The
    // names of the pipelines without one stay (`places_lookup_encodes_title_and_unlisted_with_generation`),
    // and so do all of them with the option off: measured, 6857 of 6857 were
    // read from an earlier build's cache, and 45 of 6859 made again with it on.
    pin(
        "warm identity",
        [
            section(MANIFEST, "impl Parts {", "fn exe_hash()"),
            section(
                include_str!("../src/shader_replace.rs"),
                "pub(crate) fn identity()",
                "fn folder()",
            ),
        ],
        "55b5d8094b1e19c7d87da746f38b74cc611097513e0951392718cd0262ee1428",
    );
    pin(
        "pipeline keys",
        [
            section(MAKE, "pub(crate) fn key_of", "\n}"),
            section(MAKE, "fn quad_key(", "\n}"),
            section(BLOBS, "pub(crate) fn name(", "\n}"),
            section(BLOBS, "fn path_of(", "\n}"),
            section(CREATED, "const FILE:", "const STAGES:").trim(),
            section(HOST, "pub(crate) fn describe(", "#[cfg(test)]"),
        ],
        "af5fe652584fb217da2cd664c2766e2620c796879a29440295275d51676047d0",
    );
    // Stage selection, shared SRVs and descriptor flags affect the serialized
    // root even before the first root parameter is pushed. Start at fn build(
    // because HostPipeline::new intentionally routes only the two NVIDIA
    // sun-tile compute shaders to lean=true without altering fn build or any
    // other pipeline's root signature or blob key.
    pin(
        "root signature and blob inputs",
        [
            section(HOST, "const RECTANGLES:", "pub(crate) struct Stage"),
            section(HOST, "pub(crate) fn table_srv_range_flags(", "\n}"),
            section(HOST, "fn build(", "let make = |desc:"),
            section(HOST, "fn code_bytes", "\n#[cfg(test)]"),
        ],
        "37ea12c865c11c3535d3e68d55b3ded42f715a1019eb735f65eace25d4f304be",
    );
    // Include the conversion both to and from sampler words, as well as
    // the ordered table and the places appended to the serialized root.
    pin(
        "static sampler encoding",
        [section(SAMPLERS, "type Words =", "\n#[cfg(test)]")],
        // The snapshot includes Wine priming (#3377). Native places and descriptor fields are unchanged.
        "e627e777d017f6248386f11554199c4af3cb7c988aaa0f969c35b7ed230bae37",
    );
    // Identical keys still miss if the host bucket or payload format moves.
    pin(
        "pipeline blob directory and payload",
        [
            section(
                BLOBS,
                "pub fn use_pipeline_cache(",
                "pub(crate) fn save_created(",
            ),
            section(BLOBS, "const TAG:", "fn hex_pair("),
        ],
        "5fd62137430a8b0d9804e5d61106493350da9db0e39b9e329d18a59fd6d8c074",
    );
}

#[test]
fn replacement_inputs() {
    // A stale build tree must not hide a source edit, addition or removal.
    let dir = repo().join("shaders/replace");
    let sources = files(&dir)
        .into_iter()
        .filter(|path| path.extension().is_some_and(|e| e != "md"))
        .flat_map(|path| {
            [
                path.strip_prefix(&dir)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .replace('\\', "/"),
                fs::read_to_string(path).unwrap(),
            ]
        });
    let build = include_str!("../../../apps/larp/build.rs");
    pin(
        "replacement sources and compiler options",
        sources.chain([
            section(build, "const STAGES:", "fn modified(").to_owned(),
            section(build, "fn compile(", "fn stage_replacements(").to_owned(),
            section(build, "fn replacements()", "compile_pending(jobs,").to_owned(),
        ]),
        "72d2ab481fa09674d465af98097cf5ca8bb6b4620519eb5060ff62ca79b36111",
    );
}

// larp-gpu has no SHA-256 dependency. Use one batch of the platform's
// checksum tool, with file names passed as data, never as shell code.
fn sha256(dir: &Path, names: &[String]) -> Vec<String> {
    #[cfg(windows)]
    let output = Command::new("powershell.exe")
        .current_dir(dir)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            r#"$ErrorActionPreference = 'Stop'
            foreach ($name in $env:VODKA_HASH_FILES.Split('|')) {
                (Get-FileHash -LiteralPath $name -Algorithm SHA256).Hash.ToLowerInvariant()
            }"#,
        ])
        .env("VODKA_HASH_FILES", names.join("|"))
        .output()
        .unwrap();
    #[cfg(not(windows))]
    let output = Command::new("sha256sum")
        .current_dir(dir)
        .arg("--")
        .args(names)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let hashes: Vec<_> = std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .map(|line| line.split_whitespace().next().unwrap().to_owned())
        .collect();
    assert_eq!(hashes.len(), names.len());
    hashes
}

#[test]
fn shipped_replacements() {
    let package = std::env::var_os("VODKA_SHADER_REPLACE_DIR");
    let dir = package
        .as_ref()
        .map(PathBuf::from)
        .unwrap_or_else(|| repo().join("target/shader-replace"));
    assert!(
        dir.is_dir(),
        "missing {}: build larp first or set VODKA_SHADER_REPLACE_DIR to a staged shader-replace folder",
        dir.display()
    );
    let expected: BTreeMap<_, _> = SHA256SUMS
        .lines()
        .map(|line| {
            let (digest, name) = line.split_once("  ").unwrap();
            (name, digest)
        })
        .collect();
    assert_eq!(expected.len(), 183);
    let mut names = Vec::new();
    for path in files(&dir) {
        let name = path
            .strip_prefix(&dir)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/");
        let Some((stem, ext)) = name.rsplit_once('.') else {
            continue;
        };
        if !matches!(
            ext.to_ascii_lowercase().as_str(),
            "dxil" | "views" | "interface" | "cbvs" | "srvs" | "tsrvs" | "tuavs"
        ) {
            continue;
        }
        // apps/larp builds retired shaders too. Only the packager excludes them.
        if package.is_none() && RETIRED.contains(&stem) {
            continue;
        }
        assert!(
            expected.contains_key(name.as_str()),
            "unexpected replacement: {name}"
        );
        names.push(name);
    }
    names.sort();
    for name in expected.keys() {
        assert!(
            names.binary_search_by(|s| s.as_str().cmp(name)).is_ok(),
            "missing replacement: {name}"
        );
    }
    for (name, digest) in names.iter().zip(sha256(&dir, &names)) {
        assert_eq!(
            digest,
            expected[name.as_str()],
            "v0.7.2 SHA-256 mismatch: {name}"
        );
    }
}

// Regenerated for PULSE 1.0 with the release DXC 1.8.2502.11
// (scripts/ci-dxc.ps1). The build tree also holds retired shaders;
// the packager excludes them.
const SHA256SUMS: &str = "\
29a9b3b7e9771f6f13161212b82cc83ec6afad7132f9e17a9f675b0e4d6799e3  002e93a6cc2aa355.compute.dxil
1d48092f7ddacfac7162f30d7f12e4801a52840c5072d732af0931e748c80908  002e93a6cc2aa355.compute.interface
7126f85a9f064e7dccc50e3bb2ebbce23331ecee544da7cb6b2c5ff1f0e739bb  002e93a6cc2aa355.compute.views
b837a6702c0d52707d77a9a70d89dcdfd0811dd35ed4ecb6b39dd53a16f1faa3  02737aba304c298a.compute.dxil
877c95c95cdf63b96a6f7a9369f70e439598fe886a46930c163bd4e344c05c1c  02737aba304c298a.compute.views
7cc196a3f7decc337f35036853e84d75bc9d219c416569f6efc86e17f7ddb150  07c93bfb77fecebb.compute.dxil
f075e8bae00fd0f80d636bb15bf5c68c0ea430870de2efdfc5ce2fcf6fff67c3  07c93bfb77fecebb.compute.interface
73129455323847d38a3d3d6e7b79b5e841417beaf42933924bacb4298f336391  07c93bfb77fecebb.compute.views
ce0cdabf5cfdb9036cdb796ea97632234d589e599a437350a10da375bc6807a4  07fb4c723c4241ed.compute.dxil
fb86098da7fa0e57972fda1e54cace9a47b6b1cf8db236b479e9bd2e2bc75a05  0873f80dd84a3c5c.compute.dxil
3d6eeba8a1ab25a37a93877f12d2abe8bf2e5465a24ad2bb7d787597a8197656  0873f80dd84a3c5c.compute.views
8f998b4220066541b686538048877f5cb968e414c1466b12f989b01950eab25f  08e50a381bf0a55d.compute.dxil
bffc79f1ff487e6dc688aed8c5eec8148b18389bd6a3385b14e075730956fb8a  08e50a381bf0a55d.compute.views
8c2fe4dac7ff3d25ea021ff9180e9f3995ee96ece42853d78d69cee33deb16f6  0908c3a85098c08c.compute.dxil
2b648af97334ef7a3784544820bb995d4343f3eaa5eb07496dffe0271a6f025c  0aa7934094794dbf.compute.dxil
a036d1497769df4aa1af18259cc45afaea24ea9f6331abd96c7150272bc164e7  0e64f14fae060d04.compute.dxil
6c1730e02e084751a8e948605ee01fc74906234b8651b189ded108857b2e9f09  0e64f14fae060d04.compute.interface
5312edea3305fcc21165bee3dec7f9f8ace21897573f022766e16e78ec945c15  0e64f14fae060d04.compute.views
463a908c4d4b0e6a6eea9ba3d712b6b8d1ee53a08922b0a215e6f5b6a7b5d9dc  0f9382de73901605.compute.dxil
fc87b032423b103b21b45605e9016f95818075f9f88d8a8988c86debd7abd273  0f9382de73901605.compute.views
c77225f506c4b292e47f38247af3e15bbd54c1c45434a49c2207a41f891de676  0fa0a1fcb90a8d21.compute.dxil
b53ca1d46d93935af99bc2546eb26e808c3d7d531e00f7fda4f7da682762cdfb  0fa0a1fcb90a8d21.compute.views
8e145baf5cc9635a653dbf552ea0c7e30e201d180436dc971de12d057d0ac734  1250dc0656b3c091.compute.dxil
2f3cfc3457fca89e447a4d5699b0f5c7e7948cc7f3088dea93697047c05056fd  1250dc0656b3c091.compute.views
8f2e21a8c094e5fb2a80f25f538eded5e589eb4e798fa453226d5fcac74d69dd  136986812880cead.compute.dxil
9ceceedd1b03675869a85b223629ec9ff1da03ad5171c0f49880fa855ce94280  17829ac71aab4e8d.compute.dxil
7bb487730bb950575d38746ffb8f4e572831a30d0ed40f514c53f6cac51c47b3  17829ac71aab4e8d.compute.views
8f6c4ec0e1280e03cc01469f27c6a6f2ab064879b7ac2b721b1404ee61bcf783  191ecaed66eea3b1.compute.dxil
390ffec10220d516bfd2aa332ad335ef0f5f6582a26103cc7ea283abb41088c7  1aa247ed3653b616.compute.dxil
a2ac4f6301fcc7590c01706e127de36e83e2cbe91638c5fa0552542bca62bef4  1f1fbd86759b3da2.compute.dxil
6a980e5ff4c2b6e67ce31fd77c2d88367b2a2ae88d45b5407237c24068bf5868  221925bf9ed4e06e.compute.dxil
2a0ecaa86cd4df8c4137b1324b4a79e250f4e1b2e5676fff6e16de41ccbbac05  221925bf9ed4e06e.compute.views
9f5506b77d1dcee27433a42ccf0e611502146b6fa9afaf571932089617454bd5  22f3f0f74693bff9.compute.dxil
e45bc155913b06ad959604772748922894ed611a430f1bec46feeef4ca81eccf  22f3f0f74693bff9.compute.views
e23b8ceb1be7337e717ebf50f3f2eb07f9244efb3b44743f1d5f82c56124b25d  2561af9577c47289.compute.dxil
282fa27320b215a4f5b8294153806698c27e9cd1b0fa0045860c7d66b6979456  2dc364df5d3278b8.compute.cbvs
41ca24a4450a9e602bbeabce12f5b5dd28d81c319059088c034a645949d6b098  2dc364df5d3278b8.compute.dxil
49d33864a5f0212313268e5a7076e6f658da884ccde93cf7d4698b3acfbbf9de  2dc364df5d3278b8.compute.srvs
352cb22744cb5aed96288cca5f19ca7aeb452bf7a818a88a30f05efd66289281  2dc364df5d3278b8.compute.tsrvs
aa3bf41c5350eb4b7e634c7966d0e80aae2fe4579a1814f0b7a6bd722f3919be  2dc364df5d3278b8.compute.tuavs
3125e45a19b90502f630efa33582809a4f64a65450e6c3d3ac019ed95bbac56b  306e8053bb5c7b83.compute.dxil
f3ad218639a6aad1a8110a4f27006ce13f083bad981818e0b0377a8d49ab2b23  306e8053bb5c7b83.compute.views
a0b703a22cffc14320370c9734d17ebc6bd09a63d04b7aab3e5c9a555c6b1da5  32ed072b9f845048.compute.dxil
d913c2d182243a86697638bccffd4e40758be4360444768a9152bdd06361fd06  32ed072b9f845048.compute.views
65dd39cfd716cd51553edbd636b15efe9f2475244fedfa4d516495a552461114  34fb51b8a0312e82.compute.cbvs
8b5727a4db0e9b16fe21ac8071394ebedeb535be5e9c587fd88509c0c946bfd8  34fb51b8a0312e82.compute.dxil
cc9c2c8fe03354a93e6d2c9442d67e9eda41d5a4bad127119ec36cf642064687  34fb51b8a0312e82.compute.srvs
1c3a2c9faab01c94adf4a9495d6518dee9b26623a3b998d4aeea1ee73443bd50  34fb51b8a0312e82.compute.tsrvs
d9a3b2e6824862728c862be06626eacfe1fda6fae29d0c1c665e1f35f43b89c3  34fb51b8a0312e82.compute.tuavs
eeb2c97af4eb6932bffc6706dc9b1b1f6d0d58bcb11aa378ef1e5e247f90a543  3592426e3e9142d8.compute.dxil
ef51106a7e4d434224cbc6ca94d441c1a76a22c0bbd2acdf470e68788b80bc46  3592426e3e9142d8.compute.views
ec9ff09a80b6b2b5f0aa769b96a28f1b409c07287e9898eacde7cdfd0cffe3f1  36f04a4ed0ad1d9b.compute.dxil
7d23429092f44a34548ea7896c60b10db63a38acf41884b1f19c1b79c105e2cf  36f04a4ed0ad1d9b.compute.views
18c54b305de26cb61f5d0f6ad90b4f7b87e56a5069affeba2efa68d27997c4de  381ef16494cc782d.compute.dxil
e0587003be55432308f06ff4043d1c93174446c5938a08c7932a9a1da9b3e260  381ef16494cc782d.compute.views
1e0e07592c83be0a6021295415edd204e9b1a399cad4954651c6a257efddfb81  3adb6fc86da11a5b.compute.dxil
38ea977e8549d83e71b7aabacd7689a621fb180e33ca112d311fd536112090b3  3adb6fc86da11a5b.compute.views
71a6c86cd6615f57a5a977286f52a4bf6cbe6cdf22157b7231184b15c01cc72d  3d121c93c7f9a057.compute.dxil
39b1371c4493b018e14ecbbd2ff75e078da5656bcf1cf88e771899b534ea5d15  3d121c93c7f9a057.compute.views
f98d8561d3397c4bbfb7d9d00cad14a2a9e01cd9f98f45a61ab99e086d99899e  41d9434155880e8a.compute.dxil
c759c0fa0ba6fc056f8573176b3271844c9d38b0799d40627e921e394a871bda  41d9434155880e8a.compute.views
7bef9f9abbad6c360ab2fc66542b2c207d7bf9c137a39464f79cb523e568eb92  43ce3255529b200a.compute.dxil
e16d4b6d9b6f933e4adc3e728f59c208b6e1a345410972dd846021292d2ca3c5  43ce3255529b200a.compute.views
434a458e49263db7e86b6ba61664b58ecaa36e5e7737f5e51d35f6326953e020  47c46db387f30d7e.compute.dxil
8a89cb407d20fccec866b7b1df8ff997a4498619b8cf363cdcfa4e2e435b7c09  47c46db387f30d7e.compute.views
c232d4ad6225e4bcb44b192019a98d8cc4bd3d850b1badd0279170d49dfd0cbb  4e816e1ef600ddcf.compute.dxil
6395f1a1c9fdeb8ee5bb9c76e8d90a10f74b9d63c0360a5978ed3a53b11d8c28  4e816e1ef600ddcf.compute.views
f7c5dcd0c02c74228991b845990ebb91e0810d6f746957f48cb7292a2dc9da08  51ada146938b49a2.compute.dxil
3d6eeba8a1ab25a37a93877f12d2abe8bf2e5465a24ad2bb7d787597a8197656  51ada146938b49a2.compute.views
84d93fff9fe35fcb6d40c24a5a6d64d419409893558f756f67dad91d63bbab9d  534b3645dd344ab2.compute.dxil
d3d8acbaff7af277f5d0b1bae6ae85a88b1fa298cee556bc839ee96e7387ccc3  534b3645dd344ab2.compute.views
75031b21f5d03fb243218d467af4f40dd5c0825dd76ce45a764391e08fdaa180  559d9f0184e15fe3.compute.dxil
db10a48d6a086b51257543c7d3d2da86e28c138125ab7ceb1859ca92b31fb7b6  559d9f0184e15fe3.compute.views
cf45aa5ce4682cc6d060b6293a07d569138f4712c827fe27b2059049eb9ec6fa  5f13c9550dc4ab39.compute.dxil
f1903fdc38e9a6facfbe02204bc8f6924651508acbf4b20beeb786a6a24b726e  5f13c9550dc4ab39.compute.views
6fc0aaabcf05bd0b8e3e74ee529b12492f44dcab8792424dee293efee417f42d  645f920002a6a43f.compute.dxil
1f85d50d059838331326db437973151d08f2c38c06f85f00938ef58c51c0970d  645f920002a6a43f.compute.views
f8413fd5efafc3055aba1c6f06e315f3e8ec3d240523239729d18e6cb66129f8  6871d6e4b3ac9a10.compute.dxil
1ad4d602bea28312dcc6c1bd4ca275f8dd4f535aafff5714790bf28b1c22e557  693d1d787d4a22eb.compute.dxil
682e4e34d150c0028d266860a2f601e2c487b8598e93676371ccc8ec6546fd96  693d1d787d4a22eb.compute.views
d0305be8ead7c4813b31f897ba68a8594c5b0b6cc293130a592129c20d152b22  6d7fe7745ab9c6d8.compute.dxil
ac1d543e36c1e554482959087b2e367f8136394d2b7c2c1e0b35d5b323d24ad7  6d7fe7745ab9c6d8.compute.views
d13c5620d3c2fcf21b903e8f0fff7253c2f7dfd8bf0160bf2c9c369579517bc7  6f225b641c5b0708.compute.dxil
91efa433d6c6d4f8dfdc64f6d43cd6a56503f08f5541b543999d259eb94216af  7c1419b5888b6d38.compute.dxil
c341207ffe65247deaa85313a78d1cf6e4488c2266a4f272d92c9baf75942cf5  7c649c422f6208e4.pixel.dxil
d16ee282fa9a59aaec557e72866797d3b330a39806843ea9d60effb25068f8b1  7ec122fc9eedf367.compute.dxil
57617723f910e011eba98652829bc17e23253fce4e69a800bcd22895841fc27b  7ec122fc9eedf367.compute.views
bf8db596bad34e7d66a06dec3bb7ea8ceacf98b88941ed5f2bb59271acce08dc  813783478ebb80e6.compute.dxil
d81c1849900a9777cb9f8caebf042117d74818e1e19153d63e834d98acc1ca68  813783478ebb80e6.compute.views
28b3a972307fcbd4504158fcc49348081aae9f6594797a7d996897f04ac16434  881646f629ed5b13.compute.dxil
5427b56c951ebe9845073ddd634de502a206257fed4aefb63c590e8769adab5b  881646f629ed5b13.compute.views
9ef1160a9353bcc4bd8361133ae15e136371944ea23b13082bc5b5077b540c1c  8e5d070d8d4793ea.compute.dxil
e015b0b586be0d04af7dc5b7ca47a604dda085d17eebb0e0d463b54efbbc4a77  8e5d070d8d4793ea.compute.views
368356df89d5449183fa812f507ec30c5ecdeb9ee305aa0830a459880db68cfb  926c46bab3b86bd6.compute.dxil
f6a18ec0bbb2953207457cc2e9c29839d015702d8ac50a50d4323b4e7b90d7a5  940c2635dc1312f4.compute.cbvs
6fa8c43a0c3368fd4189d8e6414b7e21e73775457285fb5d037b714acaa9cef1  940c2635dc1312f4.compute.dxil
ec06d1c1466bb8cc5bfb3f3a3bd685288bb1825330e5c2e645a31b1ace71555b  940c2635dc1312f4.compute.srvs
df55959b639161038126d970cbce83c31a6d7a0c7df551c5c280b2dbabacdbdc  940c2635dc1312f4.compute.tsrvs
064060028e2014ad8e0afdf2bb4c95afc4dfad25ff0b39b7acfaa0becb24d94d  940c2635dc1312f4.compute.tuavs
d7c036663398cc2d890d7d87cb618006ae2762d3f50148b7dd0c4cc923721ba0  96ccb14ef981fd85.compute.dxil
9149dad9066035885aa97213f3d0e42ce5d48ee798a0b89686e8ae928f9842b6  96ccb14ef981fd85.compute.interface
02ce8ca6372d63d428ff9e2c26f447514c62137041c8e04a74a7b89f24681280  96ccb14ef981fd85.compute.views
ccc82dd424d382343186a16d0d402db886e93ebe1f836740213e3f0205ef2eea  9701445db7a7e2f9.compute.dxil
9294c3485e21560c4508dea3087131c787e67404b244c06a5b22f47a2e2c266e  9701445db7a7e2f9.compute.views
166cb21e80ab8c3f93b98cb38cd9a79f30abadb4066eafb0e6cfd97ae08f9ab7  9ac4b1d124bf5473.compute.dxil
a1d61aee22cdf8252290c2ff1b55ef5fa7d313065f90048641194412848888f3  9ac4b1d124bf5473.compute.views
75fc0dcc67f7359b4157f0f79e91fc8b3a7e03ac52ee87949a9e9c577dbbd51a  9ad3577822ed8af2.compute.dxil
a5b50ae1e3c75ac7b9b39d26b3af426399300f4b3cb539b5d2d0cfc5dda9de51  9ad3577822ed8af2.compute.views
b8f5f9bcf479824b1c1b5048e3c82e74fd054e95841475d6ecc51b676f0a406b  a10179ab7eda0dc3.compute.dxil
8647048d59fbbdf0c519fcb3353f4f972d3c0f666ed6fb7ae75fb5a809240204  a1b20bc47e3c9597.compute.dxil
da9e937f22ae0d36e37f3c0269be7a1b117fc06308eb9a8ca7c96c852d722842  a1b20bc47e3c9597.compute.views
27a395fe3ddcc7129e8ae51d14346f27636036ddba2c831e1a11e196d44423d5  a1bf269d5b19f025.compute.dxil
eac80916daf5f2e219aba86bd6ffd70c66c7a930180b407d244274b8c6a05214  a25ed0e3d4d521ba.compute.dxil
eb68115b61ae2e8f63d232571adc5bf13b535989b425cb7b15c57673fb769dee  a41f0b553a07e79d.compute.dxil
b89462b632de3dfdbd2ce1eaf51ec9c988575c5ef64745a1d6b38cfdbbcecb87  a41f0b553a07e79d.compute.views
889892c62b63cef3873727a6ddc78581ed1fdde7dcad37f84b4afea2a4d6d6af  a74a0746279f960d.compute.dxil
bcb0bcdc4b73fb4cfd9268c1a4de907394b922de990cf7bafa27958d8b8115fb  a74a0746279f960d.compute.views
6b3f6fa9dfc887f741f67ed20c82da71b95457631602878171e8424922f4fedd  a96bb7e19625fc8d.compute.dxil
d978574555e3679ccebc4ad9a757836aa928804ee483191085be7b8ec2065361  a96bb7e19625fc8d.compute.views
769bc03d75280783a3c8a5cde4a61a634ccdd69bf7ed2337ad6c5f8846f72923  aeb93e0888250bd3.compute.dxil
bcb0bcdc4b73fb4cfd9268c1a4de907394b922de990cf7bafa27958d8b8115fb  aeb93e0888250bd3.compute.views
34078f891e71de6af9eb1f7728aa03e5c948b757ce87f5cdd16801e6ac79444f  afeea48bbb9913ad.compute.dxil
b21b165b9ca974373b70c08573c38ce8457925dccc9e2b7d36a4f23a2dbba610  afeea48bbb9913ad.compute.views
c34804d3a396bd14490a36b88bad173a014b5f512a4c7ea437a6baa852815e0a  b0f711280e298008.compute.dxil
eafd915b372154891e8a8972b04dd6ad5ade03ee151a2ce4d497f86f660d15cb  b0f711280e298008.compute.views
0aa7f0d41606b890fbffff0aab3ec777b89dc6228468d9c2601b32fa1553a8e3  b1317a69b11072be.compute.dxil
c037f432833e5b56213caa3a5fa0e89e3aeee68d1915068bac708c524b473137  b1e1f8b58b12a8bb.compute.dxil
75620c505692974a7fe088f78f4034db307c7ccb823477555afd0804a35258d6  b1e1f8b58b12a8bb.compute.views
d76830f637e11029bbcb6b7fcdf40456fac471ecdbf98b603c92f1b1ac26e9b1  b1eb5db361c10621.compute.dxil
7563c4f2a19f11f2a7cd3ff70619a2a865a43bc274cedb70fcf4378982d7f535  b58eb3ca6ee46427.compute.dxil
ef51106a7e4d434224cbc6ca94d441c1a76a22c0bbd2acdf470e68788b80bc46  b58eb3ca6ee46427.compute.views
36ed2cab0336d5dae48541db7d90a32e702604edf9f05a8dd1f6fd2f5d836b6a  b8f3f7979d6bbc50.compute.dxil
58850d35d2d38b9f68b32cb3b11980fe99ef53e8dc4c7febd587661ae5c2232d  b96880482a17f632.compute.dxil
cb9696c6a4683016dda166f310db8d77f9bd485ee01c882a39ebc3e8cd67eadd  be1e7049f0bd75d0.compute.dxil
a7ba78180833b496085a59299d7b3cc6f94ac833f6e0676cba60761ab9b0f0a4  be1e7049f0bd75d0.compute.views
6aaace7673dacdec4aa50cd86b1765f7e0261ea53177ffc7e10ed6dcc969c5c5  be59cd593738e557.compute.dxil
a6f86a0caa0f06a5f343daaf510f43aaa47d851f916d8b4c769691174ccdc96a  be59cd593738e557.compute.views
e4b0fedec247bec7e49f3d8e046aa030866af39be6429b517de36cd8510fb6f4  c07823591d4c66c0.compute.dxil
5769812c79dfe6013b068bf9ce721003e9d3082a7cebb731a7c766b1d0f1ff35  c2d3fdeffa839418.compute.dxil
88de9a33971c12d67111e4393dc358d1195a679b488dc97f37f0bbd1c95dbfc3  c2d3fdeffa839418.compute.views
1294af1fc5f21c6b7b3a36aa3f425ce86584d916d1f83138b42573c843471200  c3f65a5eb6b8cbb3.pixel.dxil
d6f6892321191e78974422f41c4eba557357043705aa8772b293c51b3a4ea3fb  c4183d3cbee28e8e.compute.dxil
cb9696c6a4683016dda166f310db8d77f9bd485ee01c882a39ebc3e8cd67eadd  c44697c4f620d86e.compute.dxil
a7ba78180833b496085a59299d7b3cc6f94ac833f6e0676cba60761ab9b0f0a4  c44697c4f620d86e.compute.views
b7b10ce45f054ac86f7d5e4c524d55e67a01d48d0c2b350028c74867930dc70e  ca91c1392fd098a4.compute.dxil
46791609a63699e676c3c0321528cfdd95d622ed2a736a83b06aac08afa58bde  ca91c1392fd098a4.compute.views
feed89dd705e4d041f46e688c748a56a0597a36de34e21262eaf180f7eecc93c  caf96a3229145fa6.compute.dxil
090d63a6dcd101bfc55981abd0f462f12aa185a3f38498c21fdeae2e723f83c3  caf96a3229145fa6.compute.views
b196ea9da16d79f8669f2d38a8e82a7369ba243d256c89c695481e771c6cc09a  d3c330847c597f3c.compute.dxil
04b49cb90ad78491be59d04952abc188f7d3899f99829cb695341975ce7f9d73  d50c03da6d935d87.compute.dxil
501409ad5b1e97399fdf86c1b163e9cfd5fd8c057c6bcae949a1ae6108e5b6ee  d50c03da6d935d87.compute.views
b7b10ce45f054ac86f7d5e4c524d55e67a01d48d0c2b350028c74867930dc70e  d5f6125b52723fc9.compute.dxil
fca72df707d143ab68051297672ab981236d9b47b4ecd957cb1e6ed585835d76  d5f6125b52723fc9.compute.views
52f924e575a9c07d64eca5cab66ee4a07c3cdfc62a974258465fa3fff1c154d0  d72397c79be4bd1a.compute.dxil
0d7b22c15933e3129e7c94c99827ac9f7b6239e4e39bbfa8a007d493a5178862  dbdbf36298727135.compute.dxil
d2a68657eb4e9b034a15b8ee5a6249cd0091ae5d1397d9613e65cc39f8b919e8  dbdbf36298727135.compute.interface
8fc2be7d727c1305401f3636e2af3d63c8bbddba60f74ee2bd6022b780596d08  dbdbf36298727135.compute.views
f5f1da0eba05718141facfaf45ea900fcc1a233f7d27169cb8c7ed8250454bc0  e4a9f58e3acfcf7b.compute.dxil
81db4f248b7f68385e31ab3e87098912eaf299f7d8d7201aeb279c0c01b92e48  e4a9f58e3acfcf7b.compute.interface
f21bb37e3d7eda0e7c734a3f67a81ef08e78b9533b40a164d95fb02ba11eab97  e8c962358d862e3f.compute.dxil
35c0ff6f8ec48a7eb8fa82281441a835a5da5e3095049ff4802b1bd0411a3c0f  e8c962358d862e3f.compute.views
5a201898bf3d7eb68e2be76c56797e6fab17ed4376b09de23faef0e2085fee8e  e9c39e7efe3c508d.compute.dxil
c30c2ad58a1892e8745c9b3f8c02b47004a3c4ed7c2d766a2a948559c3a151b7  e9c39e7efe3c508d.compute.views
28e2d8de7f754012c678d2fb01d4f98197f3b2a2f2e17742bb7fdf10d6e709ca  eae3498e6553afa8.compute.dxil
9a06085f1f4e6d55e6c842eb594b0e81b4fed132f7b750e991399568f7235f94  ecbdc68c0c21db6f.compute.dxil
213ce2daed189219d4f5a3b143db0521c515bdc5a4b93d84a8658a912d971a05  f0c91b4d2578f5bf.compute.cbvs
5c226477f6810fd8f9b470f75a3c6c2bbe34f083a78fddce4ae9e4de95541adf  f0c91b4d2578f5bf.compute.dxil
c8b6ec191632cfbd71d9af936c598ad188aee49defd83695e8032b18fe970e7a  f0c91b4d2578f5bf.compute.srvs
ca9081bc46269143b3da59970dea61563e7bf9a0a59e3d0ddcb28be1d981d628  f0c91b4d2578f5bf.compute.tsrvs
8066f333027e7747c5b810ea9d7d1fad9492fb1ead76e86a56804ad6fc4e2e15  f0c91b4d2578f5bf.compute.tuavs
46d0d996492f6c9c29402888641a500eca565bddb58d9a2b50ec536b685148f4  f22a76fcb967ee59.compute.dxil
1565712af5fdb73179514b98d63cd0c099867ed5b3f7ba0074bb244fef00bc7f  f22a76fcb967ee59.compute.views
c855f6afe093ed3f5d86126af72669027e672f0624c27cfcc92e3ba13f0b7f83  f607780aa8e502d0.compute.dxil
9ced871622a18c9f3ea08c9330a322e39c6338052072515118bb25d2cbbc5022  f607780aa8e502d0.compute.views
53a4d46ab8162aff49fe1757f93365a8859cccaf1d0c42d1a2aa3f9af6306757  f656e96a62bb116b.compute.dxil
4b3bd30493f945082e3d939a41cbc48df9bb8498baca0d91b9f010b3fbe33645  f656e96a62bb116b.compute.views
463a908c4d4b0e6a6eea9ba3d712b6b8d1ee53a08922b0a215e6f5b6a7b5d9dc  f76abe011ea678b3.compute.dxil
26b560e741df596114dc81cf5b8374f3226443172b716a143579ac6824868618  f76abe011ea678b3.compute.views
b91c06568d38413fd99b1d9025ab2bd1739b12209dd3f0dbcf6790f069a1831c  fb515ca95d694c18.compute.dxil
e25e31d21f0e1432138beb36c2fafd4605bbf469c2bfb2d85e0fae2eb1c5e25d  fb515ca95d694c18.compute.views
6607ca2d6fe7a3a68511d8937510fff7b8edcbf689046a33ab72275a9dc9ffd3  ffd9788ba9fec033.compute.dxil
c0ef0cc6c2cfc7f986b51f9eb8686889e66981e27eb6959a2fd0b0cc732f6488  ffd9788ba9fec033.compute.views
bf9e3fb3ce0fd55641827a7511dd027b68774deb2af7d50894310cbc66a2332b  nvidia-od/191ecaed66eea3b1.compute.dxil
";
