use std::time::Duration;

use futures_util::{Sink, SinkExt, Stream, StreamExt};
use tokio::{net::TcpStream, sync::mpsc, time::timeout};
use tokio_util::{bytes::Bytes, codec::LengthDelimitedCodec};

use crate::{Error, Result, noise::MOST};

/// More messages than a link ever has on their way. A pipe that's full isn't moving.
const DEPTH: usize = 64;
/// One message can take a while on a slow line, but not this long.
const WRITE_TIMEOUT: Duration = Duration::from_secs(20);
/// After hanging up, what the other side still sends is read for this long. Closing with something unread would make the
/// system throw away our own last words too.
const LINGER: Duration = Duration::from_secs(2);

/// Carries messages of up to 65,535 bytes to the other side and back, over the local network or the relay. It ends when
/// either side drops its own. What was sent before that still goes out.
pub struct Pipe {
    out: mpsc::Sender<Vec<u8>>,
    into: mpsc::Receiver<Vec<u8>>,
}

/// The other end of a [`Pipe`], for what does the carrying.
pub struct Carrier {
    pub out: mpsc::Receiver<Vec<u8>>,
    pub into: mpsc::Sender<Vec<u8>>,
}

impl Pipe {
    pub fn new() -> (Self, Carrier) {
        let ((out, carried), (into, arrived)) = (mpsc::channel(DEPTH), mpsc::channel(DEPTH));
        (Self { out, into: arrived }, Carrier { out: carried, into })
    }

    /// Never waits, so whoever sends can go on listening.
    pub fn send(&self, message: Vec<u8>) -> Result<()> {
        self.out.try_send(message).map_err(|_| Error::Ended)
    }

    pub async fn next(&mut self) -> Result<Vec<u8>> {
        self.into.recv().await.ok_or(Error::Ended)
    }

    /// Each message has its length before it, as 2 bytes.
    pub fn over_tcp(stream: TcpStream) -> Self {
        let _ = stream.set_nodelay(true);
        let framed = LengthDelimitedCodec::builder().length_field_type::<u16>().max_frame_length(MOST).new_framed(stream);
        let (sink, stream) = framed.split::<Bytes>();
        let sink = sink.with(async |message: Vec<u8>| Ok::<_, std::io::Error>(Bytes::from(message)));
        Self::over(Box::pin(sink), stream.map(|message| message.ok().map(|bytes| bytes.to_vec())))
    }

    /// `stream` gives nothing when a message isn't one, which ends it.
    pub fn over<E: Send + 'static>(
        sink: impl Sink<Vec<u8>, Error = E> + Unpin + Send + 'static,
        stream: impl Stream<Item = Option<Vec<u8>>> + Unpin + Send + 'static,
    ) -> Self {
        let (pipe, carrier) = Self::new();
        tokio::spawn(carry(carrier, sink, stream));
        pipe
    }
}

async fn carry<E>(
    Carrier { mut out, into }: Carrier, mut sink: impl Sink<Vec<u8>, Error = E> + Unpin,
    mut stream: impl Stream<Item = Option<Vec<u8>>> + Unpin,
) {
    let read = async move {
        while let Some(Some(message)) = stream.next().await {
            // Nobody listens anymore once we hung up.
            let _ = into.send(message).await;
        }
    };
    let write = async move {
        while let Some(message) = out.recv().await {
            if !matches!(timeout(WRITE_TIMEOUT, sink.send(message)).await, Ok(Ok(()))) {
                return;
            }
        }
        let _ = timeout(WRITE_TIMEOUT, sink.close()).await;
    };
    tokio::pin!(read);
    tokio::select! {
        () = &mut read => {}
        () = write => drop(timeout(LINGER, read).await),
    }
}
