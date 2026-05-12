use liber::{Resolver, Scratch, TransportError, YoutubeTransport, YtId};

#[derive(Debug)]
struct AppHttpsTransport;

impl YoutubeTransport for AppHttpsTransport {
    fn fetch_watch(
        &mut self,
        _id: YtId,
        _dst: &mut [u8],
    ) -> core::result::Result<usize, TransportError> {
        Err(TransportError::Fault)
    }

    fn fetch_player(
        &mut self,
        _player_path: &str,
        _dst: &mut [u8],
    ) -> core::result::Result<usize, TransportError> {
        Err(TransportError::Fault)
    }
}

fn main() {
    let id = YtId::parse("QXAm1C_ErLQ").unwrap();
    let mut transport = AppHttpsTransport;
    let mut html = [0u8; 128 * 1024];
    let mut js = [0u8; 256 * 1024];
    let mut parse = [0u8; 16 * 1024];
    let mut scratch = Scratch {
        html: &mut html,
        js: &mut js,
        parse: &mut parse,
    };

    let result =
        Resolver::default().resolve_with_transport::<_, 4096>(id, &mut transport, &mut scratch);

    assert_eq!(
        result.unwrap_err(),
        liber::Error::Transport(TransportError::Fault)
    );
    println!("plug your HTTPS client into YoutubeTransport");
}
