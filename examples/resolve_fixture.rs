use liber::{AudioMime, Resolver};

const WATCH_HTML: &[u8] = br#"
    <html>
    <script>
    var ytInitialPlayerResponse = {
        "streamingData": {
            "adaptiveFormats": [
                {
                    "itag": 140,
                    "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                    "bitrate": 128000,
                    "url": "https:\/\/rr.example\/audio-mp4\u0026range=0-"
                },
                {
                    "itag": 251,
                    "mimeType": "audio/webm; codecs=\"opus\"",
                    "bitrate": 160000,
                    "contentLength": "4096",
                    "url": "https:\/\/rr.example\/audio-opus\u0026range=0-"
                }
            ]
        }
    };
    </script>
    </html>
"#;

fn main() -> Result<(), liber::Error> {
    let resolved = Resolver::default().resolve_from_watch_html::<1024>(WATCH_HTML)?;

    assert_eq!(resolved.mime(), AudioMime::WebmOpus);
    println!(
        "itag={} bitrate={} content_type={} url={}",
        resolved.itag(),
        resolved.bitrate(),
        resolved.mime().content_type(),
        resolved.url()?
    );

    Ok(())
}
