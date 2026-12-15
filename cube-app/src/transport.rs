use std::time::Instant;

pub const NOTIFY_UUID: &str = "0783b03e-7735-b5a0-1760-a305d2795cb1";

pub struct Notification {
    pub bytes: Vec<u8>,
    pub utc: String,
    pub elapsed: i64,
}

#[cfg(windows)]
pub use winrt::Link;

#[cfg(windows)]
mod winrt {
    use std::{
        sync::{Arc, Mutex},
        time::Duration,
    };

    use anyhow::{Context, Result, ensure};
    use tokio::{sync::mpsc, time::timeout};
    use windows::{
        Devices::Bluetooth::{
            Advertisement::{
                BluetoothLEAdvertisementReceivedEventArgs, BluetoothLEAdvertisementWatcher,
                BluetoothLEScanningMode,
            },
            BluetoothAddressType, BluetoothCacheMode, BluetoothConnectionStatus, BluetoothLEDevice,
            GenericAttributeProfile::{
                GattCharacteristic, GattCharacteristicProperties,
                GattClientCharacteristicConfigurationDescriptorValue, GattCommunicationStatus,
                GattDeviceService, GattSession, GattValueChangedEventArgs, GattWriteOption,
            },
        },
        Foundation::TypedEventHandler,
        Storage::Streams::{DataReader, DataWriter, IBuffer},
        core::GUID,
    };

    use super::{Instant, Notification};
    use crate::{protocol, storage};

    const ADDRESS: u64 = 0xcf3016017170;
    const SERVICE: GUID = GUID::from_u128(0x0783b03e_7735_b5a0_1760_a305d2795cb0);
    const NOTIFY: GUID = GUID::from_u128(0x0783b03e_7735_b5a0_1760_a305d2795cb1);
    const WRITE: GUID = GUID::from_u128(0x0783b03e_7735_b5a0_1760_a305d2795cb2);

    struct Scan(BluetoothLEAdvertisementWatcher, i64);
    impl Drop for Scan {
        fn drop(&mut self) {
            let _ = self.0.Stop();
            let _ = self.0.RemoveReceived(self.1);
        }
    }

    pub struct Link {
        device: BluetoothLEDevice,
        session: GattSession,
        service: Option<GattDeviceService>,
        notify: Option<(GattCharacteristic, i64)>,
        write: Option<GattCharacteristic>,
    }

    impl Drop for Link {
        fn drop(&mut self) {
            if let Some((notify, token)) = self.notify.take() {
                let _ = notify.RemoveValueChanged(token);
            }
            let _ = self.session.SetMaintainConnection(false);
            self.write.take();
            if let Some(service) = self.service.take() {
                let _ = service.Close();
            }
            let _ = self.session.Close();
            let _ = self.device.Close();
        }
    }

    fn read_buffer(buffer: IBuffer) -> windows::core::Result<Vec<u8>> {
        let reader = DataReader::FromBuffer(&buffer)?;
        let mut bytes = vec![0; buffer.Length()? as usize];
        reader.ReadBytes(&mut bytes)?;
        Ok(bytes)
    }

    fn scan() -> Result<(Scan, mpsc::Receiver<BluetoothAddressType>)> {
        let watcher = BluetoothLEAdvertisementWatcher::new()?;
        watcher.SetScanningMode(BluetoothLEScanningMode::Active)?;
        let (tx, rx) = mpsc::channel(1);
        let matched = Arc::new(Mutex::new((false, false)));
        let mut expected = protocol::ADDRESS;
        expected.reverse();
        let token = watcher.Received(&TypedEventHandler::<
            BluetoothLEAdvertisementWatcher,
            BluetoothLEAdvertisementReceivedEventArgs,
        >::new(move |_, args| {
            let Some(args) = args.as_ref() else {
                return Ok(());
            };
            if args.BluetoothAddress()? != ADDRESS {
                return Ok(());
            }
            let advert = args.Advertisement()?;
            let name = advert.LocalName()?;
            let mut matched = matched.lock().expect("advertisement mutex");
            if !name.is_empty() {
                matched.0 = name == protocol::NAME;
            }
            for entry in advert.ManufacturerData()? {
                if entry.CompanyId()? == 0 {
                    matched.1 = read_buffer(entry.Data()?)?.ends_with(&expected);
                }
            }
            let address_type = args.BluetoothAddressType()?;
            if matched.0
                && matched.1
                && matches!(
                    address_type,
                    BluetoothAddressType::Random | BluetoothAddressType::Public
                )
            {
                let _ = tx.try_send(address_type);
            }
            Ok(())
        }))?;
        let scan = Scan(watcher, token);
        scan.0.Start()?;
        Ok((scan, rx))
    }

    impl Link {
        pub async fn connect(
            origin: Instant,
        ) -> Result<(Self, mpsc::UnboundedReceiver<Notification>)> {
            let (_scan, mut matches) = scan().context("starting Windows BLE scan")?;
            let address_type = timeout(Duration::from_secs(25), matches.recv())
                .await
                .context("cube not found; wake it with a face turn and close any other cube app")?
                .context("Bluetooth watcher closed")?;
            timeout(Duration::from_secs(15), Self::open(address_type, origin))
                .await
                .context("opening the cube timed out")?
        }

        async fn open(
            address_type: BluetoothAddressType,
            origin: Instant,
        ) -> Result<(Self, mpsc::UnboundedReceiver<Notification>)> {
            let device = BluetoothLEDevice::FromBluetoothAddressWithBluetoothAddressTypeAsync(
                ADDRESS,
                address_type,
            )?
            .await
            .context("Windows saw the cube but could not open it")?;
            let session = GattSession::FromDeviceIdAsync(&device.BluetoothDeviceId()?)?.await?;
            let mut link = Self {
                device,
                session,
                service: None,
                notify: None,
                write: None,
            };
            link.session.SetMaintainConnection(true)?;
            link.service = Some({
                let result = link
                    .device
                    .GetGattServicesForUuidWithCacheModeAsync(
                        SERVICE,
                        BluetoothCacheMode::Uncached,
                    )?
                    .await?;
                ensure!(
                    result.Status()? == GattCommunicationStatus::Success,
                    "main cube service unavailable: {:?}",
                    result.Status()?
                );
                let services = result.Services()?;
                ensure!(
                    services.Size()? == 1,
                    "expected exactly one MoYu main service"
                );
                services.GetAt(0)?
            });
            let service = link.service.as_ref().expect("opened service");
            let notify = Self::characteristic(service, NOTIFY).await?;
            let write = Self::characteristic(service, WRITE).await?;
            ensure!(
                notify
                    .CharacteristicProperties()?
                    .contains(GattCharacteristicProperties::Notify),
                "MoYu Notify characteristic unavailable"
            );
            ensure!(
                write
                    .CharacteristicProperties()?
                    .contains(GattCharacteristicProperties::Write),
                "MoYu Write characteristic unavailable"
            );
            let (sender, receiver) = mpsc::unbounded_channel();
            let token = notify.ValueChanged(&TypedEventHandler::<
                GattCharacteristic,
                GattValueChangedEventArgs,
            >::new(move |_, args| {
                if let Some(args) = args.as_ref() {
                    let elapsed = origin.elapsed().as_nanos().min(i64::MAX as u128) as i64;
                    let utc = storage::utc_now();
                    let bytes = read_buffer(args.CharacteristicValue()?)?;
                    let _ = sender.send(Notification {
                        bytes,
                        utc,
                        elapsed,
                    });
                }
                Ok(())
            }))?;
            link.notify = Some((notify, token));
            link.write = Some(write);
            let (notify, _) = link
                .notify
                .as_ref()
                .expect("registered notification handler");
            let status = notify
                .WriteClientCharacteristicConfigurationDescriptorWithResultAsync(
                    GattClientCharacteristicConfigurationDescriptorValue::Notify,
                )?
                .await?
                .Status()?;
            ensure!(
                status == GattCommunicationStatus::Success,
                "notification subscription failed: {status:?}"
            );
            Ok((link, receiver))
        }

        async fn characteristic(
            service: &GattDeviceService,
            uuid: GUID,
        ) -> Result<GattCharacteristic> {
            let result = service
                .GetCharacteristicsForUuidWithCacheModeAsync(uuid, BluetoothCacheMode::Uncached)?
                .await?;
            ensure!(
                result.Status()? == GattCommunicationStatus::Success,
                "could not read characteristic {uuid:?}"
            );
            let characteristics = result.Characteristics()?;
            ensure!(
                characteristics.Size()? == 1,
                "expected exactly one {uuid:?} characteristic"
            );
            Ok(characteristics.GetAt(0)?)
        }

        pub fn connected(&self) -> Result<bool> {
            Ok(self.device.ConnectionStatus()? == BluetoothConnectionStatus::Connected)
        }

        pub async fn send(&self, packet: &[u8; 20]) -> Result<()> {
            let operation = {
                let writer = DataWriter::new()?;
                writer.WriteBytes(packet)?;
                let buffer = writer.DetachBuffer()?;
                let write = self.write.as_ref().context("cube link is not ready")?;
                write.WriteValueWithResultAndOptionAsync(
                    &buffer,
                    GattWriteOption::WriteWithResponse,
                )?
            };
            let status = timeout(Duration::from_secs(5), async { operation.await })
                .await??
                .Status()?;
            ensure!(
                status == GattCommunicationStatus::Success,
                "cube write failed: {status:?}"
            );
            Ok(())
        }
    }
}

#[cfg(not(windows))]
pub struct Link;

#[cfg(not(windows))]
impl Link {
    pub async fn connect(
        _: Instant,
    ) -> anyhow::Result<(Self, tokio::sync::mpsc::UnboundedReceiver<Notification>)> {
        anyhow::bail!("this local Bluetooth adapter requires Windows")
    }
    pub fn connected(&self) -> anyhow::Result<bool> {
        Ok(false)
    }
    pub async fn send(&self, _: &[u8; 20]) -> anyhow::Result<()> {
        anyhow::bail!("Bluetooth unavailable")
    }
}
