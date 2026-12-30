//! The saved network, in the partition `nvs`.

use bridge::network::{Network, SAVED};
use embassy_embedded_hal::adapter::BlockingAsync;
use esp_bootloader_esp_idf::partitions::{
    DataPartitionSubType, FlashRegion, FlashStorage, PARTITION_TABLE_MAX_LEN, PartitionType,
    read_partition_table,
};
use sequential_storage::cache::{Cache, CacheImpl};
use sequential_storage::map::{MapConfig, MapStorage};

/// The key of the network.
const NETWORK: u8 = 0;
/// The network with its key, in whole words.
const BUFFER: usize = (SAVED + 1).next_multiple_of(4) + 4;

type Region<'a> = BlockingAsync<FlashRegion<'a, 'static>>;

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

    /// The saved network. None too if the partition holds something else, as
    /// that of the firmware before.
    pub async fn load(&mut self) -> Option<Network> {
        let mut buffer = [0; BUFFER];
        let mut map = self.map()?;
        match map.fetch_item::<&[u8]>(&mut buffer, &NETWORK).await {
            Ok(bytes) => bytes.and_then(Network::from_bytes),
            Err(e) => {
                log::warn!("store: {e:?}");
                None
            }
        }
    }

    /// Saves the network, and tells whether it can be read back.
    pub async fn save(&mut self, network: &Network) -> bool {
        let bytes = network.to_bytes();
        let mut buffer = [0; BUFFER];
        if let Some(mut map) = self.map() {
            let mut result = map
                .store_item(&mut buffer, &NETWORK, &bytes.as_slice())
                .await;
            if let Err(e) = &result {
                // Something else was in the partition.
                log::warn!("store: {e:?}, erasing the partition");
                result = match map.erase_all().await {
                    Ok(()) => {
                        map.store_item(&mut buffer, &NETWORK, &bytes.as_slice())
                            .await
                    }
                    Err(e) => Err(e),
                };
            }
            if let Err(e) = result {
                log::error!("store: {e:?}");
            }
        }
        self.load().await.as_ref() == Some(network)
    }
}
