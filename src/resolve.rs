use core::fmt;

use crate::scan::{
    JsonObjectIter, json_array_field, json_object_after_marker, json_object_field,
    json_string_field_to_fixed, json_u64_field, query_value_to_fixed,
};
use crate::{Error, FixedStr, Result, TransportError, YoutubeTransport, YtId};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioMime {
    WebmOpus,
    Mp4Aac,
    WebmVorbis,
    Unknown,
}

impl AudioMime {
    #[inline]
    pub const fn content_type(self) -> &'static str {
        match self {
            Self::WebmOpus | Self::WebmVorbis => "audio/webm",
            Self::Mp4Aac => "audio/mp4",
            Self::Unknown => "application/octet-stream",
        }
    }

    #[inline]
    pub const fn is_supported(self) -> bool {
        !matches!(self, Self::Unknown)
    }

    fn from_mime_type(mime_type: &[u8]) -> Self {
        if starts_with_ascii_case(mime_type, b"audio/webm")
            && contains_ascii_case(mime_type, b"opus")
        {
            Self::WebmOpus
        } else if starts_with_ascii_case(mime_type, b"audio/mp4")
            && contains_ascii_case(mime_type, b"mp4a")
        {
            Self::Mp4Aac
        } else if starts_with_ascii_case(mime_type, b"audio/webm")
            && contains_ascii_case(mime_type, b"vorbis")
        {
            Self::WebmVorbis
        } else {
            Self::Unknown
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioSelector {
    PreferOpus,
    PreferAac,
    HighestBitrate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResolverConfig {
    pub selector: AudioSelector,
}

impl Default for ResolverConfig {
    #[inline]
    fn default() -> Self {
        Self {
            selector: AudioSelector::PreferOpus,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct ResolvedAudio<const URL: usize> {
    url: FixedStr<URL>,
    mime: AudioMime,
    bitrate: u32,
    itag: u32,
    content_len: Option<u64>,
}

impl<const URL: usize> ResolvedAudio<URL> {
    #[inline]
    pub const fn url_bytes(&self) -> &[u8] {
        self.url.as_bytes()
    }

    #[inline]
    pub fn url(&self) -> Result<&str> {
        self.url.as_str()
    }

    #[inline]
    pub const fn mime(&self) -> AudioMime {
        self.mime
    }

    #[inline]
    pub const fn bitrate(&self) -> u32 {
        self.bitrate
    }

    #[inline]
    pub const fn itag(&self) -> u32 {
        self.itag
    }

    #[inline]
    pub const fn content_len(&self) -> Option<u64> {
        self.content_len
    }
}

impl<const URL: usize> fmt::Debug for ResolvedAudio<URL> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedAudio")
            .field("url_len", &self.url.len())
            .field("mime", &self.mime)
            .field("bitrate", &self.bitrate)
            .field("itag", &self.itag)
            .field("content_len", &self.content_len)
            .finish()
    }
}

#[derive(Debug)]
pub struct Scratch<'a> {
    pub html: &'a mut [u8],
    pub js: &'a mut [u8],
    pub parse: &'a mut [u8],
}

#[derive(Clone, Copy, Debug)]
pub struct Resolver {
    config: ResolverConfig,
}

impl Resolver {
    #[inline]
    pub const fn new(config: ResolverConfig) -> Self {
        Self { config }
    }

    #[inline]
    pub const fn config(&self) -> ResolverConfig {
        self.config
    }

    pub fn resolve_with_transport<T, const URL: usize>(
        &self,
        id: YtId,
        transport: &mut T,
        scratch: &mut Scratch<'_>,
    ) -> Result<ResolvedAudio<URL>>
    where
        T: YoutubeTransport,
    {
        let len = transport
            .fetch_watch(id, scratch.html)
            .map_err(Error::Transport)?;
        if len > scratch.html.len() {
            return Err(Error::Transport(TransportError::Capacity));
        }
        self.resolve_from_watch_html(&scratch.html[..len])
    }

    #[inline]
    pub fn resolve_from_watch_html<const URL: usize>(
        &self,
        watch_html: &[u8],
    ) -> Result<ResolvedAudio<URL>> {
        let player_response = json_object_after_marker(watch_html, b"ytInitialPlayerResponse")?;
        self.resolve_from_player_response(player_response)
    }

    pub fn resolve_from_player_response<const URL: usize>(
        &self,
        player_response: &[u8],
    ) -> Result<ResolvedAudio<URL>> {
        let streaming_data = json_object_field(player_response, b"streamingData")?
            .ok_or(crate::ParseError::MissingField)?;

        let mut best = BestCandidate::default();
        let mut saw_cipher_audio = false;
        let mut out_url = FixedStr::<URL>::new();

        if let Some(array) = json_array_field(streaming_data, b"adaptiveFormats")? {
            self.scan_format_array(array, &mut best, &mut saw_cipher_audio, &mut out_url)?;
        }
        if let Some(array) = json_array_field(streaming_data, b"formats")? {
            self.scan_format_array(array, &mut best, &mut saw_cipher_audio, &mut out_url)?;
        }

        if best.score == 0 {
            return if saw_cipher_audio {
                Err(Error::UnsupportedPlayer)
            } else {
                Err(Error::NoAudioFormat)
            };
        }

        Ok(ResolvedAudio {
            url: out_url,
            mime: best.mime,
            bitrate: best.bitrate,
            itag: best.itag,
            content_len: best.content_len,
        })
    }

    fn scan_format_array<const URL: usize>(
        &self,
        array: &[u8],
        best: &mut BestCandidate,
        saw_cipher_audio: &mut bool,
        out_url: &mut FixedStr<URL>,
    ) -> Result<()> {
        let mut iter = JsonObjectIter::new(array)?;
        while let Some(format) = iter.next()? {
            let mut mime_text = FixedStr::<192>::new();
            if !json_string_field_to_fixed(format, b"mimeType", &mut mime_text)? {
                continue;
            }
            let mime = AudioMime::from_mime_type(mime_text.as_bytes());
            if !mime.is_supported() {
                continue;
            }

            let bitrate = json_u64_field(format, b"bitrate")?
                .or(json_u64_field(format, b"averageBitrate")?)
                .unwrap_or(0)
                .min(u64::from(u32::MAX)) as u32;
            let itag = json_u64_field(format, b"itag")?
                .unwrap_or(0)
                .min(u64::from(u32::MAX)) as u32;
            let content_len = json_u64_field(format, b"contentLength")?;
            let score = self.score(mime, bitrate);

            if score <= best.score {
                continue;
            }

            let mut candidate_url = FixedStr::<URL>::new();
            if json_string_field_to_fixed(format, b"url", &mut candidate_url)? {
                out_url.clear();
                out_url.push_bytes(candidate_url.as_bytes())?;
                *best = BestCandidate {
                    score,
                    mime,
                    bitrate,
                    itag,
                    content_len,
                };
                continue;
            }

            let mut cipher = FixedStr::<4096>::new();
            if json_string_field_to_fixed(format, b"signatureCipher", &mut cipher)? {
                *saw_cipher_audio = true;
                let mut cipher_url = FixedStr::<URL>::new();
                if query_value_to_fixed(cipher.as_bytes(), b"url", &mut cipher_url)?
                    && !query_value_present(cipher.as_bytes(), b"s")
                {
                    out_url.clear();
                    out_url.push_bytes(cipher_url.as_bytes())?;
                    *best = BestCandidate {
                        score,
                        mime,
                        bitrate,
                        itag,
                        content_len,
                    };
                }
            }
        }
        Ok(())
    }

    fn score(&self, mime: AudioMime, bitrate: u32) -> u64 {
        let mime_rank = match self.config.selector {
            AudioSelector::PreferOpus => match mime {
                AudioMime::WebmOpus => 3,
                AudioMime::Mp4Aac => 2,
                AudioMime::WebmVorbis => 1,
                AudioMime::Unknown => 0,
            },
            AudioSelector::PreferAac => match mime {
                AudioMime::Mp4Aac => 3,
                AudioMime::WebmOpus => 2,
                AudioMime::WebmVorbis => 1,
                AudioMime::Unknown => 0,
            },
            AudioSelector::HighestBitrate => usize::from(mime.is_supported()),
        } as u64;

        (mime_rank << 32) | u64::from(bitrate)
    }
}

impl Default for Resolver {
    #[inline]
    fn default() -> Self {
        Self::new(ResolverConfig::default())
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct BestCandidate {
    score: u64,
    mime: AudioMime,
    bitrate: u32,
    itag: u32,
    content_len: Option<u64>,
}

impl Default for AudioMime {
    #[inline]
    fn default() -> Self {
        Self::Unknown
    }
}

fn query_value_present(query: &[u8], key: &[u8]) -> bool {
    let mut pos = 0;
    while pos < query.len() {
        let pair_start = pos;
        while pos < query.len() && query[pos] != b'&' {
            pos += 1;
        }
        let pair = &query[pair_start..pos];
        if let Some(eq) = pair.iter().position(|&byte| byte == b'=')
            && &pair[..eq] == key
        {
            return true;
        }
        pos += usize::from(pos < query.len());
    }
    false
}

fn starts_with_ascii_case(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.len() >= needle.len() && haystack[..needle.len()].eq_ignore_ascii_case(needle)
}

fn contains_ascii_case(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WATCH: &[u8] = br#"
        <script>
        var ytInitialPlayerResponse = {
            "streamingData": {
                "adaptiveFormats": [
                    {
                        "itag": 140,
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                        "bitrate": 128000,
                        "contentLength": "1000",
                        "url": "https:\/\/rr.test\/m4a\u0026range=0-"
                    },
                    {
                        "itag": 251,
                        "mimeType": "audio/webm; codecs=\"opus\"",
                        "bitrate": 160000,
                        "contentLength": "900",
                        "url": "https:\/\/rr.test\/opus\u0026range=0-"
                    }
                ]
            }
        };
        </script>
    "#;

    #[test]
    fn resolves_pre_signed_audio_from_watch_html() {
        let resolved = Resolver::default()
            .resolve_from_watch_html::<512>(WATCH)
            .unwrap();
        assert_eq!(resolved.mime(), AudioMime::WebmOpus);
        assert_eq!(resolved.itag(), 251);
        assert_eq!(resolved.bitrate(), 160000);
        assert_eq!(resolved.content_len(), Some(900));
        assert_eq!(resolved.url(), Ok("https://rr.test/opus&range=0-"));
    }

    #[test]
    fn can_prefer_aac() {
        let resolver = Resolver::new(ResolverConfig {
            selector: AudioSelector::PreferAac,
        });
        let resolved = resolver.resolve_from_watch_html::<512>(WATCH).unwrap();
        assert_eq!(resolved.mime(), AudioMime::Mp4Aac);
        assert_eq!(resolved.itag(), 140);
    }

    #[test]
    fn rejects_cipher_only_audio() {
        let watch = br#"var ytInitialPlayerResponse = {"streamingData":{"adaptiveFormats":[{"mimeType":"audio/webm; codecs=\"opus\"","bitrate":1,"signatureCipher":"url=https%3A%2F%2Frr.test%2Fa&s=abc&sp=sig"}]}};"#;
        let err = Resolver::default()
            .resolve_from_watch_html::<512>(watch)
            .unwrap_err();
        assert_eq!(err, Error::UnsupportedPlayer);
    }

    #[test]
    fn lower_scored_oversized_url_does_not_fail_resolution() {
        let watch = br#"var ytInitialPlayerResponse = {"streamingData":{"adaptiveFormats":[{"mimeType":"audio/webm; codecs=\"opus\"","bitrate":160000,"url":"https:\/\/rr.test\/opus"},{"mimeType":"audio/mp4; codecs=\"mp4a.40.2\"","bitrate":128000,"url":"https:\/\/rr.test\/this-url-is-too-long-for-the-output-buffer"}]}};"#;
        let resolved = Resolver::default()
            .resolve_from_watch_html::<32>(watch)
            .unwrap();
        assert_eq!(resolved.mime(), AudioMime::WebmOpus);
        assert_eq!(resolved.url(), Ok("https://rr.test/opus"));
    }

    #[derive(Debug)]
    struct FixtureTransport {
        watch: &'static [u8],
    }

    impl YoutubeTransport for FixtureTransport {
        fn fetch_watch(
            &mut self,
            _id: YtId,
            dst: &mut [u8],
        ) -> core::result::Result<usize, TransportError> {
            if self.watch.len() > dst.len() {
                return Err(TransportError::Capacity);
            }
            dst[..self.watch.len()].copy_from_slice(self.watch);
            Ok(self.watch.len())
        }

        fn fetch_player(
            &mut self,
            _player_path: &str,
            _dst: &mut [u8],
        ) -> core::result::Result<usize, TransportError> {
            Err(TransportError::Fault)
        }
    }

    #[test]
    fn resolves_through_caller_transport() {
        let mut transport = FixtureTransport { watch: WATCH };
        let mut html = [0u8; 4096];
        let mut js = [0u8; 16];
        let mut parse = [0u8; 16];
        let mut scratch = Scratch {
            html: &mut html,
            js: &mut js,
            parse: &mut parse,
        };
        let id = YtId::parse("dQw4w9WgXcQ").unwrap();

        let resolved = Resolver::default()
            .resolve_with_transport::<_, 512>(id, &mut transport, &mut scratch)
            .unwrap();

        assert_eq!(resolved.mime(), AudioMime::WebmOpus);
        assert_eq!(resolved.itag(), 251);
    }

    #[test]
    fn propagates_transport_capacity() {
        let mut transport = FixtureTransport { watch: WATCH };
        let mut html = [0u8; 8];
        let mut js = [0u8; 16];
        let mut parse = [0u8; 16];
        let mut scratch = Scratch {
            html: &mut html,
            js: &mut js,
            parse: &mut parse,
        };
        let id = YtId::parse("dQw4w9WgXcQ").unwrap();

        let err = Resolver::default()
            .resolve_with_transport::<_, 512>(id, &mut transport, &mut scratch)
            .unwrap_err();

        assert_eq!(err, Error::Transport(TransportError::Capacity));
    }
}
