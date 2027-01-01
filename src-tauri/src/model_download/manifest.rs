// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Pinned SHA256 digests for first-party model files.
//!
//! Model binaries are downloaded over HTTPS and then mmap-parsed (safetensors)
//! or fed to ONNX Runtime, so a tampered or corrupted download is a native
//! code-adjacent attack surface. Every LFS-tracked binary in the registry is
//! pinned here; a freshly downloaded file whose hash doesn't match is deleted
//! and the download fails loudly.
//!
//! Small non-LFS text files (config.json, vocab.txt, tokenizer configs) are
//! not pinned - HuggingFace's tree API only exposes SHA256 for LFS objects,
//! and these files are plain-text parsed, not mmap'd. User-supplied
//! `custom_model_url` downloads are intentionally exempt: bringing your own
//! model is an explicit opt-in (mirrors LM Studio / Ollama BYO-model policy).
//!
//! Digests sourced from `https://huggingface.co/api/models/<repo>/tree/main`
//! (LFS oid = SHA256) on 2026-07-03. When a registry model is added or its
//! revision changes, refresh the pins from the same API. An entry with a pinned
//! `revision` (Cohere Transcribe 2 Nano) has its text files pinned as well: they
//! cannot change under us, so their digests were computed from the files.

use sha2::{Digest, Sha256};
use std::io::Read;

/// (repo_id, file_path, sha256) pins for registry model files.
const PINNED_DIGESTS: &[(&str, &str, &str)] = &[
    // parakeet-tdt-0.6b-v3, Core ML variant (a Model Update, see models/updates.rs).
    // Every file is pinned, the small text files too: computed on 2027-01-01
    // from revision 7dd20fe6b1797d35f5e3307e8b1732d9a178edfe.
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "Preprocessor.mlmodelc/coremldata.bin",
        "dbde3f2300842c1fd51ef3ff948a0bcffe65ffd2dca10707f2509f32c1d65b1d",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "Preprocessor.mlmodelc/metadata.json",
        "2a98699e22d279dd37fa1d238aeb1c6db1df0d6fad687775324157689d8f3acf",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "Preprocessor.mlmodelc/model.mil",
        "4b8518a956450fec57f06c2a21bdffc26973f7f1fa6842fb38fe917f896b6b93",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "Preprocessor.mlmodelc/weights/weight.bin",
        "129b76e3aeafa8afa3ea76d995b964b145fe83700d579f6ff42c4c38fa0968ea",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "Preprocessor.mlmodelc/analytics/coremldata.bin",
        "c9beeb989c8d66f8be11df59bc6df277ec76cee404f6865b46243835ef562f6d",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "Encoder.mlmodelc/coremldata.bin",
        "d48034a167a82e88fc3df64f60af963ab3983538271175b8319e7d5720a0fb86",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "Encoder.mlmodelc/metadata.json",
        "da24da9cca943fb29d7fa8e376d57fca7cb3aa08ca51b956b0b0e56813f087e9",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "Encoder.mlmodelc/model.mil",
        "ed7b19156ca29fa7dfd6891deb9fda4b0e8893f68597c985d135736546a43808",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "Encoder.mlmodelc/weights/weight.bin",
        "e2020f323703477a5b21d7c2d282c403e371afb5962e79877e3033e73ba6f421",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "Encoder.mlmodelc/analytics/coremldata.bin",
        "42e638870d73f26b332918a3496ce36793fbb413a81cbd3d16ba01328637a105",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "Decoder.mlmodelc/coremldata.bin",
        "18647af085d87bd8f3121c8a9b4d4564c1ede038dab63d295b4e745cf2d7fb99",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "Decoder.mlmodelc/metadata.json",
        "a39e93cd8371b8ded92635c7804fcd0590f0d1dd9415c6d19a0484be073077d9",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "Decoder.mlmodelc/model.mil",
        "ef2a0a281695398a62fde86ac269c68f73d5b578d7ed3b31f2ba91a2d1ea1f35",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "Decoder.mlmodelc/weights/weight.bin",
        "48adf0f0d47c406c8253d4f7fef967436a39da14f5a65e66d5a4b407be355d41",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "Decoder.mlmodelc/analytics/coremldata.bin",
        "4238c4e81ecd0dc94bd7dfbb60f7e2cc824107c1ffe0387b8607b72833dba350",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "JointDecisionv3.mlmodelc/coremldata.bin",
        "f5fc08b741400f0088492c9e839418b1e18522f19cba28d361dd030c5f398342",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "JointDecisionv3.mlmodelc/metadata.json",
        "d9307211b9a37e0f0ac260c7660b1571a3de25841035cfdf9b58fd40425f890f",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "JointDecisionv3.mlmodelc/model.mil",
        "be60732943389a047175111a83f8839f3eb39d4803adafa828a0871b2f39818d",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "JointDecisionv3.mlmodelc/weights/weight.bin",
        "4e0e63d840032f7f07ddb1d64446051166281e5491bf22da8a945c41f6eedb3e",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "JointDecisionv3.mlmodelc/analytics/coremldata.bin",
        "26def4bf73dd56d29dee21c8ef97cb8969e62f6120ed1adc91e46828e2737b6c",
    ),
    (
        "FluidInference/parakeet-tdt-0.6b-v3-coreml",
        "parakeet_vocab.json",
        "7ec60e05f1b24480736ec0eed40900f4626bce1fa9a60fd700ec7e2a59198735",
    ),
    // Cohere Transcribe 2 Nano for Core ML (`models/updates.rs`), every file:
    // computed on 2027-01-01 from revision
    // e7abe35295a4d6e7cea3d8c81655f7223f10b31f and checked against the Hub.
    (
        "FluidInference/cohere-transcribe-2.0-nano-coreml",
        "q8/cohere_encoder_v3.mlmodelc/coremldata.bin",
        "a8a91233101c67e7cf5b20651960075b78cb84ddfefe5ddcbf2ff364c1505192",
    ),
    (
        "FluidInference/cohere-transcribe-2.0-nano-coreml",
        "q8/cohere_encoder_v3.mlmodelc/metadata.json",
        "35483b73da322692e7900ed793e8aa8430a89da6bc436f021fee4d32a2e4a5ab",
    ),
    (
        "FluidInference/cohere-transcribe-2.0-nano-coreml",
        "q8/cohere_encoder_v3.mlmodelc/model.mil",
        "f3e39a468d1056b3aaab655dc1d4a56fc51052c50f5ca75c647e4e72e7b1461a",
    ),
    (
        "FluidInference/cohere-transcribe-2.0-nano-coreml",
        "q8/cohere_encoder_v3.mlmodelc/weights/weight.bin",
        "6c7432dab450c7ada136c3b7efaceaac68cbddfba32c0cf664b07e79c8229475",
    ),
    (
        "FluidInference/cohere-transcribe-2.0-nano-coreml",
        "q8/cohere_encoder_v3.mlmodelc/analytics/coremldata.bin",
        "c467108ec9242bedfdc18019cd433fd7af1aeaeee579b1ca7282f7cb78cc0287",
    ),
    (
        "FluidInference/cohere-transcribe-2.0-nano-coreml",
        "q8/cohere_cross_kv.mlmodelc/coremldata.bin",
        "31d91870cebca71a254aaac74d610a9bfb5255a69e35314b0c4acaf1979fdf56",
    ),
    (
        "FluidInference/cohere-transcribe-2.0-nano-coreml",
        "q8/cohere_cross_kv.mlmodelc/metadata.json",
        "1a6b24a3e0a9061e104950c7cb67f4aba648f8318973b8477b7ed9abc6392bff",
    ),
    (
        "FluidInference/cohere-transcribe-2.0-nano-coreml",
        "q8/cohere_cross_kv.mlmodelc/model.mil",
        "3da561cffc85ae35d080fd3183a937de2d68f98b15a1b5904d47cc5bb928ed9f",
    ),
    (
        "FluidInference/cohere-transcribe-2.0-nano-coreml",
        "q8/cohere_cross_kv.mlmodelc/weights/weight.bin",
        "9bb78b81803bcbf2e4d194dfebf2e84a96359fc56d94404bab3a80b661d328d7",
    ),
    (
        "FluidInference/cohere-transcribe-2.0-nano-coreml",
        "q8/cohere_cross_kv.mlmodelc/analytics/coremldata.bin",
        "d0a57fa09e967b8dc6cf4c7eee3f18573851e5fad59f88ec8d9342c87e544393",
    ),
    (
        "FluidInference/cohere-transcribe-2.0-nano-coreml",
        "q8/cohere_decoder_cache_external_v5_int8.mlmodelc/coremldata.bin",
        "a9135d4ea66cc3b0458b91426fd82e574e973ce25ffeb974c14db90043fe8725",
    ),
    (
        "FluidInference/cohere-transcribe-2.0-nano-coreml",
        "q8/cohere_decoder_cache_external_v5_int8.mlmodelc/metadata.json",
        "2b476dae224f26b5ce2b997e81d6426283435165667e347132ac453c19870395",
    ),
    (
        "FluidInference/cohere-transcribe-2.0-nano-coreml",
        "q8/cohere_decoder_cache_external_v5_int8.mlmodelc/model.mil",
        "96d840cbd1117078d602cf2b6015b641f9369322c4acd78f0f2d3f693aed0f86",
    ),
    (
        "FluidInference/cohere-transcribe-2.0-nano-coreml",
        "q8/cohere_decoder_cache_external_v5_int8.mlmodelc/weights/weight.bin",
        "1151b9245a6a68e1fd2479805e6032943ba20e9903d53ec54442602010cf728b",
    ),
    (
        "FluidInference/cohere-transcribe-2.0-nano-coreml",
        "q8/cohere_decoder_cache_external_v5_int8.mlmodelc/analytics/coremldata.bin",
        "d2db31cba9f1bce69328b494634b0e600c0d3edd6839821d4a143357711fafd3",
    ),
    (
        "FluidInference/cohere-transcribe-2.0-nano-coreml",
        "q8/vocab.json",
        "43439bf10b6818ed8df748a119abd0c8bd8d4d783baf5fa470d3a16903311076",
    ),
    // parakeet-tdt-0.6b-v3
    (
        "istupakov/parakeet-tdt-0.6b-v3-onnx",
        "encoder-model.onnx",
        "98a74b21b4cc0017c1e7030319a4a96f4a9506e50f0708f3a516d02a77c96bb1",
    ),
    (
        "istupakov/parakeet-tdt-0.6b-v3-onnx",
        "encoder-model.onnx.data",
        "9a22d372c51455c34f13405da2520baefb7125bd16981397561423ed32d24f36",
    ),
    (
        "istupakov/parakeet-tdt-0.6b-v3-onnx",
        "decoder_joint-model.onnx",
        "e978ddf6688527182c10fde2eb4b83068421648985ef23f7a86be732be8706c1",
    ),
    (
        "istupakov/parakeet-tdt-0.6b-v3-onnx",
        "decoder_joint-model.int8.onnx",
        "eea7483ee3d1a30375daedc8ed83e3960c91b098812127a0d99d1c8977667a70",
    ),
    (
        "istupakov/parakeet-tdt-0.6b-v3-onnx",
        "nemo128.onnx",
        "a9fde1486ebfcc08f328d75ad4610c67835fea58c73ba57e3209a6f6cf019e9f",
    ),
    // parakeet-eou-120m
    (
        "altunenes/parakeet-rs",
        "realtime_eou_120m-v1-onnx/encoder.onnx",
        "d472887cc38a784a5bfc21c2dbe247639edc3b3f9992388d8ceceaec07256b5b",
    ),
    (
        "altunenes/parakeet-rs",
        "realtime_eou_120m-v1-onnx/decoder_joint.onnx",
        "9d2553ac043c2fc5f69e970769b0fb8ab9103fbfdeb7d26a1ea9729d4bd2dddd",
    ),
    // qwen3-asr-0.6b (digests from HF tree API, 2026-07-19; tokenizer.json is
    // LFS-tracked in this repo so it gets a pin too)
    (
        "andrewleech/qwen3-asr-0.6b-onnx",
        "encoder.int4.onnx",
        "3c027f880f677615de85e1f6934906e1d5d77624b724096d33accef99c753eed",
    ),
    (
        "andrewleech/qwen3-asr-0.6b-onnx",
        "decoder_init.int4.onnx",
        "6d54633bbb9e6b1ecf372f218d04adb3bf6f2bfc442ce55c988526d532896faa",
    ),
    (
        "andrewleech/qwen3-asr-0.6b-onnx",
        "decoder_step.int4.onnx",
        "7eaa4f31d5eb6ae2937ff45222c32f692f2d5ac29b46cbae9046da332a9f317d",
    ),
    (
        "andrewleech/qwen3-asr-0.6b-onnx",
        "decoder_weights.int4.data",
        "d68cd1c0695a7ba42651d06b1bc1158e2e58af5f9adbb6dba874fbbb8a4f22cf",
    ),
    (
        "andrewleech/qwen3-asr-0.6b-onnx",
        "embed_tokens.bin",
        "e80150119fa5f7e56e85aed64c3a02d5c78eb7a37cfdcb973d0987316f15bee2",
    ),
    (
        "andrewleech/qwen3-asr-0.6b-onnx",
        "tokenizer.json",
        "bd2a97b55c8f7f9c328c73ee9b9178771037e9f566dfca8e238a063d41cbac92",
    ),
    // cohere-transcribe-2-nano (revision 6ce832f, 2026-12-30)
    (
        "istupakov/cohere-transcribe-2.0-nano-onnx",
        "encoder-model.fp16.onnx",
        "70d47974de55cf7de246c4937fee8d99f558718cad954cd9630f37fa01abb953",
    ),
    (
        "istupakov/cohere-transcribe-2.0-nano-onnx",
        "encoder-model.int8.onnx",
        "6dbf416a67c1fd426b4b14af46351da7ab04d6068db56160cd56c5e515dd9534",
    ),
    (
        "istupakov/cohere-transcribe-2.0-nano-onnx",
        "decoder-model.int8.onnx",
        "294c0e8cbedd6e4a1dca5b35fb9a01e76ece91e398ca434f2ac2cbeef1a88598",
    ),
    (
        "istupakov/cohere-transcribe-2.0-nano-onnx",
        "config.json",
        "eb91ef4310ed2d7d7e3ec712c4c36c8cd5ac4abe832db1d67e0c8b2f3529402e",
    ),
    (
        "istupakov/cohere-transcribe-2.0-nano-onnx",
        "vocab.txt",
        "21ab6cd6f8e45f78021764f2e904e66434ff3a82508463a7f0a218eada320899",
    ),
    // t5-mini-grammar
    (
        "visheratin/t5-efficient-mini-grammar-correction",
        "encoder_model_quantized.onnx",
        "67bb9f9b0db9a50eca338e6297a15b30c73042b3292b42b113c10df882140a24",
    ),
    (
        "visheratin/t5-efficient-mini-grammar-correction",
        "init_decoder_model_quantized.onnx",
        "d11979f42ce0aaad68e6b59a5583632968dbe1bfebab713467c0dc2b5f079fe9",
    ),
];

/// Look up the pinned SHA256 for a registry model file, if one exists.
pub fn pinned_sha256(repo_id: &str, file_path: &str) -> Option<&'static str> {
    PINNED_DIGESTS
        .iter()
        .find(|(repo, file, _)| *repo == repo_id && *file == file_path)
        .map(|(_, _, digest)| *digest)
}

/// Streams `path` through SHA256 and compares it against the pinned digest
/// for `(repo_id, file_path)`. No-op `Ok` when the file has no pin. On a
/// mismatch the file is deleted (so a retry re-downloads) and an error is
/// returned. Runs on a blocking thread - model files can be multi-GB.
pub async fn verify_pinned_file(
    repo_id: &str,
    file_path: &str,
    on_disk: &std::path::Path,
) -> Result<(), String> {
    let Some(expected) = pinned_sha256(repo_id, file_path) else {
        return Ok(());
    };

    let disk_path = on_disk.to_path_buf();
    let actual = tokio::task::spawn_blocking(move || hash_file(&disk_path))
        .await
        .map_err(|e| format!("hash task join error: {e}"))??;

    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        let _ = std::fs::remove_file(on_disk);
        Err(format!(
            "SHA256 mismatch for {file_path}: expected {expected} got {actual}. \
             The download may be corrupted or tampered with - it has been removed, please retry."
        ))
    }
}

/// SHA256 of a file, streamed in 64KB chunks.
fn hash_file(path: &std::path::Path) -> Result<String, String> {
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("open {} for hash: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("read {} for hash: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_registry_binary_has_a_pin() {
        for entry in crate::models::MODEL_REGISTRY {
            for file in entry.model_files {
                let is_binary = file.ends_with(".onnx")
                    || file.ends_with(".data")
                    || file.ends_with(".bin")
                    || file.ends_with(".safetensors");
                if is_binary {
                    assert!(
                        pinned_sha256(entry.repo_id, file).is_some(),
                        "registry binary {}/{} has no pinned SHA256 - add it to PINNED_DIGESTS",
                        entry.repo_id,
                        file
                    );
                }
            }
        }
    }

    #[test]
    fn lookup_misses_return_none() {
        assert!(pinned_sha256("unknown/repo", "model.onnx").is_none());
        assert!(pinned_sha256("istupakov/parakeet-tdt-0.6b-v3-onnx", "config.json").is_none());
    }

    #[tokio::test]
    async fn verify_rejects_and_deletes_tampered_file() {
        let dir = std::env::temp_dir().join("echophrase-test-manifest");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("encoder-model.onnx");
        std::fs::write(&path, b"tampered bytes").unwrap();

        let result = verify_pinned_file(
            "istupakov/parakeet-tdt-0.6b-v3-onnx",
            "encoder-model.onnx",
            &path,
        )
        .await;

        assert!(result.is_err());
        assert!(!path.exists(), "tampered file must be deleted");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn verify_skips_unpinned_files() {
        let dir = std::env::temp_dir().join("echophrase-test-manifest-unpinned");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("config.json");
        std::fs::write(&path, b"{}").unwrap();

        let result =
            verify_pinned_file("istupakov/parakeet-tdt-0.6b-v3-onnx", "config.json", &path).await;

        assert!(result.is_ok());
        assert!(path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
