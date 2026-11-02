//! Self-hosted public files only. All text processing and inference runs in the browser.
use axum::{
    body::Body,
    http::{header, StatusCode},
    response::{IntoResponse, Response},
};
use tokio::io::AsyncReadExt;

pub async fn serve(path: &str) -> Response {
    let small = match path {
        "pronunciation.js" => Some((
            "application/javascript",
            include_str!("../../static/tts/pronunciation.js"),
        )),
        "background.js" => Some((
            "application/javascript",
            include_str!("../../static/tts/background.js"),
        )),
        "player.js" => Some((
            "application/javascript",
            include_str!("../../static/tts/player.js"),
        )),
        "worker.js" => Some((
            "application/javascript",
            include_str!("../../static/tts/worker.js"),
        )),
        "shruti.js" => Some((
            "application/javascript",
            include_str!("../../static/tts/shruti.js"),
        )),
        "storage.js" => Some((
            "application/javascript",
            include_str!("../../static/tts/storage.js"),
        )),
        "preferences.js" => Some((
            "application/javascript",
            include_str!("../../static/tts/preferences.js"),
        )),
        "settings.js" => Some((
            "application/javascript",
            include_str!("../../static/tts/settings.js"),
        )),
        "text.js" => Some((
            "application/javascript",
            include_str!("../../static/tts/text.js"),
        )),
        "player.css" => Some(("text/css", include_str!("../../static/tts/player.css"))),
        "licenses/Apache-2.0.txt" => Some((
            "text/plain; charset=utf-8",
            include_str!("../../static/tts/licenses/Apache-2.0.txt"),
        )),
        "licenses/GPL-3.0.txt" => Some((
            "text/plain; charset=utf-8",
            include_str!("../../static/tts/licenses/GPL-3.0.txt"),
        )),
        "licenses/ONNX-Runtime-MIT.txt" => Some((
            "text/plain; charset=utf-8",
            include_str!("../../static/tts/licenses/ONNX-Runtime-MIT.txt"),
        )),
        "licenses/Piper-phonemize-MIT.txt" => Some((
            "text/plain; charset=utf-8",
            include_str!("../../static/tts/licenses/Piper-phonemize-MIT.txt"),
        )),
        "licenses/CC-BY-SA-4.0.txt" => Some((
            "text/plain; charset=utf-8",
            include_str!("../../static/tts/licenses/CC-BY-SA-4.0.txt"),
        )),
        "THIRD_PARTY_NOTICES.md" => Some((
            "text/plain; charset=utf-8",
            include_str!("../../static/tts/THIRD_PARTY_NOTICES.md"),
        )),
        _ => None,
    };
    if let Some((content_type, body)) = small {
        return (
            [
                (header::CONTENT_TYPE, content_type),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            body,
        )
            .into_response();
    }
    let Some(relative) = path.strip_prefix("assets/") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let parts: Vec<_> = relative.split('/').collect();
    let allowed = relative == "manifest.json"
        || (parts.len() == 2
            && !parts[0].is_empty()
            && !parts[0].starts_with('.')
            && parts[0]
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            && matches!(
                parts[1],
                "sherpa-runtime.js"
                    | "sherpa-bindings.js"
                    | "sherpa.wasm"
                    | "ne.data"
                    | "en.data"
                    | "phonemizer-runtime.js"
                    | "phonemizer-bindings.js"
                    | "phonemizer.wasm"
                    | "phonemizer.data"
                    | "ne-MODEL_CARD"
                    | "en-MODEL_CARD"
                    | "model-config.json"
                    | "ort.mjs"
                    | "ort-wasm-simd-threaded.mjs"
                    | "ort-wasm-simd-threaded.wasm"
                    | "pyodide.mjs"
                    | "pyodide.asm.js"
                    | "pyodide.asm.wasm"
                    | "python_stdlib.zip"
                    | "pyodide-lock.json"
                    | "shruti-frontend.zip"
                    | "shruti-vocab.json"
                    | "shruti-export.json"
                    | "shruti-front.onnx"
                    | "shruti-acoustic.onnx"
                    | "shruti-decoder.onnx"
                    | "espeak-source.zip"
                    | "phonemizer-source.zip"
            ));
    if !allowed {
        return StatusCode::NOT_FOUND.into_response();
    }
    let root = std::env::var("TTS_ASSET_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| {
            std::path::PathBuf::from(
                std::env::var("STATIC_DIR").unwrap_or_else(|_| "./static".into()),
            )
            .join("tts/assets")
        });
    let Ok(file) = tokio::fs::File::open(root.join(relative)).await else {
        return (
            StatusCode::NOT_FOUND,
            "TTS assets are not installed. Run scripts/prepare-nepali-tts.py.",
        )
            .into_response();
    };
    let length = file.metadata().await.ok().map(|m| m.len());
    let stream = futures::stream::try_unfold(file, |mut file| async {
        let mut bytes = vec![0; 64 * 1024];
        let count = file.read(&mut bytes).await?;
        if count == 0 {
            return Ok::<_, std::io::Error>(None);
        }
        bytes.truncate(count);
        Ok(Some((bytes, file)))
    });
    let content_type = if relative.ends_with(".wasm") {
        "application/wasm"
    } else if relative.ends_with(".js") || relative.ends_with(".mjs") {
        "application/javascript"
    } else if relative.ends_with(".json") {
        "application/json"
    } else {
        "application/octet-stream"
    };
    let mut response = Body::from_stream(stream).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, content_type.parse().unwrap());
    headers.insert(
        header::CACHE_CONTROL,
        if relative == "manifest.json" {
            "no-cache"
        } else {
            "public, max-age=31536000, immutable"
        }
        .parse()
        .unwrap(),
    );
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    if let Some(length) = length {
        headers.insert(header::CONTENT_LENGTH, length.into());
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_public_speech_files_can_be_served() {
        for path in [
            "../.env",
            "assets/../.env",
            "assets/.hidden/ne.data",
            "assets/v1/../../.env",
            "assets/v1/private.txt",
            "licenses/../../.env",
        ] {
            assert_eq!(serve(path).await.status(), StatusCode::NOT_FOUND, "{path}");
        }
        let worker = serve("worker.js").await;
        assert_eq!(worker.status(), StatusCode::OK);
        assert_eq!(
            worker.headers()[header::CONTENT_TYPE],
            "application/javascript"
        );
        assert_eq!(serve("licenses/GPL-3.0.txt").await.status(), StatusCode::OK);
    }
}
