//! What is saved, in the partition `nvs`: the network, the token and the
//! trial of a new firmware.

use bridge::network::{Network, SAVED};
use bridge::token::Token;
use bridge::trial::Trial;
use embassy_embedded_hal::adapter::BlockingAsync;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::mutex::Mutex;
use esp_bootloader_esp_idf::partitions::{
    DataPartitionSubType, FlashRegion, FlashStorage, PARTITION_TABLE_MAX_LEN, PartitionType,
    read_partition_table,
};
use sequential_storage::cache::{Cache, CacheImpl};
use sequential_storage::map::{MapConfig, MapStorage};

/// The keys.
const NETWORK: u8 = 0;
const TOKEN: u8 = 1;
const TRIAL: u8 = 2;
/// Saved in place of a token or a trial that is no more. It is neither.
const NONE: &[u8] = &[0xff];
/// The longest item, the network, with its key, in whole words.
const BUFFER: usize = (SAVED + 1).next_multiple_of(4) + 4;

type Region<'a> = BlockingAsync<FlashRegion<'a, 'static>>;

pub type Shared = Mutex<CriticalSectionRawMutex, Store>;

pub struct Store {
    flash: FlashStorage<'static>,
}

impl Store {
    pub fn new(flash: FlashStorage<'static>) -> Self {
        Store { flash }
    }

    fn map(&mut self) -> Option<MapStorage<u8, Region<'_>, impl CacheImpl<u8>>> {
        let mut table = [0; PARTITION_TABLE_MAX_LEN];
        let nvs = read_partition_table(&mut self.flash, &mut table)
            .and_then(|t| t.find_partition(PartitionType::Data(DataPartitionSubType::Nvs)));
        let Ok(Some(nvs)) = nvs else {
            log::error!("store: no partition nvs: {:?}", nvs.err());
            return None;
        };
        let size = nvs.len();
        let region = nvs.as_flash_region(&mut self.flash).ok()?;
        let config = MapConfig::try_new(0..size).ok()?;
        Some(MapStorage::new(
            BlockingAsync::new(region),
            config,
            Cache::new_uncached(),
        ))
    }

    /// The flash itself, for `ota.rs`.
    pub fn flash(&mut self) -> &mut FlashStorage<'static> {
        &mut self.flash
    }

    /// The bytes saved under `key`, in `buffer`. None too if the partition
    /// holds something else, as that of the firmware before.
    async fn get<'b>(&mut self, key: u8, buffer: &'b mut [u8; BUFFER]) -> Option<&'b [u8]> {
        let mut map = self.map()?;
        match map.fetch_item::<&[u8]>(buffer, &key).await {
            Ok(bytes) => bytes,
            Err(e) => {
                log::warn!("store: {e:?}");
                None
            }
        }
    }

    /// Saves `bytes` under `key`, and tells whether they can be read back.
    async fn put(&mut self, key: u8, bytes: &[u8]) -> bool {
        let mut buffer = [0; BUFFER];
        if let Some(mut map) = self.map() {
            let mut result = map.store_item(&mut buffer, &key, &bytes).await;
            if let Err(e) = &result {
                // Something else was in the partition.
                log::warn!("store: {e:?}, erasing the partition");
                result = match map.erase_all().await {
                    Ok(()) => map.store_item(&mut buffer, &key, &bytes).await,
                    Err(e) => Err(e),
                };
            }
            if let Err(e) = result {
                log::error!("store: {e:?}");
            }
        }
        self.get(key, &mut buffer).await == Some(bytes)
    }

    /// The saved network.
    pub async fn network(&mut self) -> Option<Network> {
        let mut buffer = [0; BUFFER];
        let bytes = self.get(NETWORK, &mut buffer).await?;
        Network::from_bytes(bytes)
    }

    pub async fn save_network(&mut self, network: &Network) -> bool {
        self.put(NETWORK, &network.to_bytes()).await
    }

    /// The saved token, empty if there is none.
    pub async fn token(&mut self) -> Token {
        let mut buffer = [0; BUFFER];
        let bytes = self.get(TOKEN, &mut buffer).await.unwrap_or_default();
        let text = core::str::from_utf8(bytes).unwrap_or_default();
        text.try_into().unwrap_or_default()
    }

    pub async fn save_token(&mut self, token: &Token) -> bool {
        // An empty one gets a byte that no token has.
        let bytes = if token.is_empty() {
            NONE
        } else {
            token.as_bytes()
        };
        self.put(TOKEN, bytes).await
    }

    /// The trial of a new firmware, see `ota.rs`.
    pub async fn trial(&mut self) -> Option<Trial> {
        let mut buffer = [0; BUFFER];
        Trial::from_bytes(self.get(TRIAL, &mut buffer).await?)
    }

    pub async fn save_trial(&mut self, trial: Option<Trial>) -> bool {
        match trial {
            Some(trial) => self.put(TRIAL, &trial.to_bytes()).await,
            None => self.put(TRIAL, NONE).await,
        }
    }
}
