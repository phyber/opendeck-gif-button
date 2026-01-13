// Show gifs on a button
use anyhow::Result;
use base64ct::{
    Base64,
    Encoding,
};
use image::{
    AnimationDecoder,
    Delay,
    ImageFormat,
};
use image::codecs::gif::GifDecoder;
use openaction::{
    async_trait,
    get_instance,
    register_action,
    run,
    Action,
    ActionUuid,
    Instance,
    InstanceId,
    OpenActionResult,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::collections::HashMap;
use std::fs::File;
use std::io::{
    BufReader,
    Cursor,
};
use std::path::PathBuf;
use std::sync::LazyLock;
use tokio::sync::Mutex;
use tokio::task::AbortHandle;
use tokio::time::sleep;

// Abort handles so we can kill spawned threads on disappear.
static ABORT_HANDLES: LazyLock::<Mutex<HashMap<String, AbortHandle>>> = LazyLock::new(|| {
    Mutex::new(HashMap::new())
});


#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct GifSettings {
    path: Option<String>,
}

// Decoded gif frame data
struct GifFrameData {
    delay: Delay,
    data: String,
}

// Load a gif and play it.
async fn gif_player(
    instance_id: InstanceId,
    path: PathBuf,
) -> Result<()> {
    log::info!(
        "gif_player: loading and decoding gif: {path}",
        path=path.display(),
    );

    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let decoder = GifDecoder::new(reader)?;
    let frames = decoder.into_frames();

    // Turn the frames into a Vec of GifFrameData. This contains the frame
    // delays and each frame as a base64 string.
    log::info!("gif_player: converting gif frames to GifFrameData");

    // Buffer for the conversion of the gif to png.
    let mut buf: Vec<u8> = Vec::new();

    let b64_frames: Vec<GifFrameData> = frames
        .collect_frames()?
        .iter()
        .map(|frame| {
            let delay = frame.delay();

            let _ = frame
                .buffer()
                .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png);

            let b64 = Base64::encode_string(&buf);

            // Clear the buffer ready for the next frame.
            buf.clear();

            GifFrameData {
                delay,
                data: format!("data:image/png;base64,{b64}"),
            }
        })
        .collect();

    log::info!("gif_player: getting button instance from instance_id: {instance_id}");

    let Some(instance) = get_instance(instance_id).await else {
        log::warn!("gif_player: couldn't get instance from instance_id");
        return Ok(());
    };

    // Loop playing the gif until terminated.
    log::info!("gif_player: starting main loop");

    loop {
        for frame in &b64_frames {
            instance.set_image(Some(&frame.data), None).await?;
            sleep(frame.delay.into()).await;
        }
    }
}

struct GifAction;
#[async_trait]
impl Action for GifAction {
    const UUID: ActionUuid = "io.github.phyber.opendeck.gif.gif";
    type Settings = GifSettings;

    // When the button appears, start a gif player.
    async fn will_appear(
        &self,
        instance: &Instance,
        settings: &Self::Settings,
    ) -> OpenActionResult<()> {
        let instance_id = instance.instance_id.clone();

        log::info!("will_appear: gif button with id:{instance_id}");

        let path = match &settings.path {
            None => return Ok(()),
            Some(path) => PathBuf::from(path),
        };

        let join_handle = tokio::spawn(async move {
            if let Err(error) = gif_player(instance_id, path).await {
                log::warn!("Failed to run gif player: {error}");
            }
        });

        // Get the AbortHandle since it's easier to keep track of (no generics).
        let abort_handle = join_handle.abort_handle();

        ABORT_HANDLES
            .lock()
            .await
            .entry(instance.instance_id.clone())
            .insert_entry(abort_handle);

        Ok(())
    }

    // If this instance of the button is disappearing, kill the gif player.
    async fn will_disappear(
        &self,
        instance: &Instance,
        _settings: &Self::Settings,
    ) -> OpenActionResult<()> {
        let instance_id = &instance.instance_id;

        log::info!("will_disappear: gif button with id:{instance_id}");

        let handles = ABORT_HANDLES
            .lock()
            .await;

        if let Some(abort_handle) = handles.get(instance_id) {
            abort_handle.abort();
        }

        Ok(())
    }
}

#[tokio::main]
async fn main() -> OpenActionResult<()> {
    {
        use simplelog::{
            ColorChoice,
            Config,
            LevelFilter,
            TermLogger,
            TerminalMode,
        };

        if let Err(error) = TermLogger::init(
            LevelFilter::Debug,
            Config::default(),
            TerminalMode::Stdout,
            ColorChoice::Never,
        ) {
            eprintln!("Logger initialization failed: {error}");
        }
    }

    register_action(GifAction).await;

    run(std::env::args().collect()).await
}
