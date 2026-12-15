"""BLE diagnostics for the MoYu WeiLong WRM V10 AI on Windows."""

import argparse
import asyncio
import json
import logging
import math
import sys
import time
from contextlib import AsyncExitStack
from datetime import datetime, timezone
from pathlib import Path


CUBE_NAME = "WCU_MY32_7170"
CUBE_ADDRESS = "CF:30:16:01:71:70"
# Computed independently with .NET AES-CBC for the configured physical cube.
EXPECTED_CUBE_INFO = bytes.fromhex("213af8d395db9bf4ae64897aa37215b81d1b4051")
MAIN_SERVICE = "0783b03e-7735-b5a0-1760-a305d2795cb0"
NOTIFY_CHARACTERISTIC = "0783b03e-7735-b5a0-1760-a305d2795cb1"
WRITE_CHARACTERISTIC = "0783b03e-7735-b5a0-1760-a305d2795cb2"
LOG = logging.getLogger(__name__)


def windows_address_type(device):
    if sys.platform != "win32":
        return None

    # Bleak exposes the WinRT advertisement and scan response on BLEDevice.details.
    for field in ("adv", "scan"):
        packet = getattr(device.details, field, None)
        address_type = getattr(packet, "bluetooth_address_type", None)
        if address_type is not None and address_type.name in ("PUBLIC", "RANDOM"):
            return address_type.name.lower()
    return None


def select_cube(discovered, record):
    record("scan_finished", device_count=len(discovered))

    target = None
    for device, advertisement in discovered.values():
        name = advertisement.local_name or device.name
        LOG.info("  %s  %r  RSSI %s dBm", device.address, name, advertisement.rssi)
        if device.address.upper() == CUBE_ADDRESS:
            target = device, advertisement

    if target is None:
        raise RuntimeError("Cube address not found. Disconnect it from other apps, turn a face to wake it, and retry.")

    device, advertisement = target
    address_type = windows_address_type(device)
    details = {
        "address": device.address,
        "address_type": address_type,
        "device_name": device.name,
        "local_name": advertisement.local_name,
        "rssi_dbm": advertisement.rssi,
        "tx_power_dbm": advertisement.tx_power,
        "service_uuids": advertisement.service_uuids,
        "manufacturer_data_hex": {
            f"0x{company:04x}": data.hex() for company, data in advertisement.manufacturer_data.items()
        },
        "service_data_hex": {uuid: data.hex() for uuid, data in advertisement.service_data.items()},
    }
    LOG.info("Cube advertisement %s", json.dumps(details))
    record("cube_advertisement", **details)
    if advertisement.local_name and advertisement.local_name != CUBE_NAME:
        raise RuntimeError(f"Cube address matched, but its advertised name was {advertisement.local_name!r}.")
    return device, address_type, advertisement


def verified_cube_info_request():
    from protocol import CUBE_INFO_REQUEST, CubeCodec, verify_codec

    verify_codec()
    codec = CubeCodec(CUBE_ADDRESS)
    request = codec.encrypt(CUBE_INFO_REQUEST)
    if request != EXPECTED_CUBE_INFO or codec.decrypt(request) != CUBE_INFO_REQUEST:
        raise RuntimeError("The Cube Info request failed the independent check for this address")
    return codec, CUBE_INFO_REQUEST, request


async def diagnose(args, record):
    from bleak import BleakClient, BleakScanner

    codec = plaintext = request = None
    if args.cube_info or args.moves:
        from protocol import decode_move_history

        codec, plaintext, request = verified_cube_info_request()
        record("protocol_verified", address=CUBE_ADDRESS)

    cube_seen = asyncio.Event()
    observation_done = asyncio.Event()
    disconnected = asyncio.Event()
    received = 0
    waiting_for_info = False
    info_reply = None
    last_counter = None
    move_count = 0
    seen_opcodes = set()

    def on_advertisement(device, advertisement):
        if device.address.upper() == CUBE_ADDRESS and advertisement.local_name == CUBE_NAME:
            cube_seen.set()

    def on_disconnected(_client):
        disconnected.set()
        observation_done.set()

    def on_notification(characteristic, data):
        nonlocal received, info_reply, last_counter, move_count
        raw_hex = data.hex()
        record("notification", direction="RX", characteristic_uuid=characteristic.uuid,
               length=len(data), raw_hex=raw_hex)
        received += 1
        if not args.moves:
            LOG.info("RX %s (%d bytes) %s", characteristic.uuid, len(data), raw_hex)
        if not waiting_for_info or (info_reply is not None and not args.moves):
            return
        try:
            packet = codec.decrypt(bytes(data))
        except ValueError as error:
            record("decode_error", characteristic_uuid=characteristic.uuid, message=str(error))
            return
        record("decoded_notification", raw_hex=raw_hex, plaintext_hex=packet.hex(), opcode=packet[0])
        if packet[0] == 0xA1 and info_reply is None:
            info_reply = packet
            observation_done.set()
        if not args.moves or info_reply is None or info_reply[1:9] != b"WCU_MY32":
            return
        if packet[0] == 0xA5:
            counter, history = decode_move_history(packet)
            # The first packet can contain turns from before this connection.
            advance = 1 if last_counter is None else (counter - last_counter) % 256
            moves = history[:min(advance, len(history))][::-1]
            record("move_packet", counter=counter, history_newest_first=history, moves=moves,
                   counter_baseline=last_counter is None, missing_moves=max(0, advance - len(history)))
            last_counter = counter
            if moves:
                move_count += sum(move["move"] is not None for move in moves)
                LOG.info("Moves (counter %d): %s", counter,
                         " ".join(move["move"] or f"?{move['code']}" for move in moves))
            if advance > len(history):
                LOG.warning("Move counter advanced by %d, with only %d history slots available.", advance, len(history))
        elif packet[0] == 0xA4 and packet[1] <= 100:
            record("battery", percent=packet[1])
            LOG.info("Battery %d%%.", packet[1])
        elif packet[0] != 0xA1 and packet[0] not in seen_opcodes:
            seen_opcodes.add(packet[0])
            LOG.info("Received opcode 0x%02X. Raw and decrypted bytes are in the log.", packet[0])

    LOG.info("Scanning for %s (%s) for up to %g seconds.", CUBE_NAME, CUBE_ADDRESS, args.scan_seconds)
    record("scan_started", target_address=CUBE_ADDRESS, target_name=CUBE_NAME)
    async with AsyncExitStack() as connection:
        async with BleakScanner(on_advertisement) as scanner:
            try:
                await asyncio.wait_for(cube_seen.wait(), timeout=args.scan_seconds)
            except TimeoutError:
                pass
            device, address_type, advertisement = select_cube(scanner.discovered_devices_and_advertisement_data, record)
            if args.scan_only:
                return
            if request is not None:
                manufacturer_data = advertisement.manufacturer_data.get(0x0000, b"")
                expected_mac = bytes.fromhex(CUBE_ADDRESS.replace(":", ""))[::-1]
                if advertisement.local_name != CUBE_NAME or not manufacturer_data.endswith(expected_mac):
                    raise RuntimeError("Cube Info requires the expected advertised name and manufacturer address")

            LOG.info("Connecting to %s.", device.address)
            record("connecting", address=device.address)
            winrt = {"address_type": address_type} if address_type else {}
            # Keep the WinRT watcher active while Windows opens the advertised device.
            client = await connection.enter_async_context(
                BleakClient(device, disconnected_callback=on_disconnected, pair=False, winrt=winrt)
            )

        LOG.info("Connected. Discovered GATT services and characteristics:")
        record("connected", address=device.address)
        for service in client.services:
            LOG.info("  Service %s", service.uuid)
            record("gatt_service", uuid=service.uuid, handle=service.handle)
            for characteristic in service.characteristics:
                LOG.info("    %s [%s]", characteristic.uuid, ", ".join(characteristic.properties))
                record("gatt_characteristic", service_uuid=service.uuid, uuid=characteristic.uuid,
                       handle=characteristic.handle, properties=characteristic.properties)

        main_service = client.services.get_service(MAIN_SERVICE)
        if main_service is None:
            raise RuntimeError("The expected MoYu main service is missing.")
        notify = main_service.get_characteristic(NOTIFY_CHARACTERISTIC)
        write = main_service.get_characteristic(WRITE_CHARACTERISTIC)
        if notify is None or "notify" not in notify.properties:
            raise RuntimeError("The expected MoYu notification characteristic is missing or lacks Notify.")
        if write is None or not {"write", "write-without-response"}.intersection(write.properties):
            raise RuntimeError("The expected MoYu write characteristic is missing or lacks Write properties.")

        record("subscribing", characteristic_uuid=notify.uuid)
        await client.start_notify(notify, on_notification)
        record("subscribed", characteristic_uuid=notify.uuid)
        if request is None:
            LOG.info("Subscribed. Turn a few faces during the %g-second observation window.", args.listen_seconds)
        else:
            waiting_for_info = True
            record("request_attempt", direction="TX", characteristic_uuid=write.uuid, opcode=0xA1,
                   length=len(request), raw_hex=request.hex(), plaintext_hex=plaintext.hex())
            LOG.info("Sending one verified Cube Info request to %s.", device.address)
            await asyncio.wait_for(client.write_gatt_char(write, request, response="write" in write.properties),
                                   timeout=args.listen_seconds)
            record("request_sent", opcode=0xA1)

        try:
            await asyncio.wait_for(observation_done.wait(), timeout=args.listen_seconds)
        except TimeoutError:
            pass
        if disconnected.is_set() or not client.is_connected:
            record("disconnected", address=device.address, unexpected=True, notification_count=received)
            raise RuntimeError(f"Cube disconnected during observation after {received} notification(s).")
        if request is not None:
            if info_reply is None:
                raise RuntimeError("No Cube Info response arrived after the single request")
            if info_reply[1:9] != b"WCU_MY32":
                raise RuntimeError(f"Unexpected Cube Info model bytes {info_reply[1:9].hex()}")
            hardware = f"{info_reply[9]}.{info_reply[10]}"
            firmware = f"{info_reply[11]}.{info_reply[12]}"
            record("cube_info", model="WCU_MY32", hardware_version=hardware, firmware_version=firmware)
            LOG.info("Cube Info: WCU_MY32, hardware %s, firmware %s.", hardware, firmware)

        if args.moves:
            LOG.info("Ready. Turn a few faces during the %g-second observation window.", args.listen_seconds)
            try:
                await asyncio.wait_for(disconnected.wait(), timeout=args.listen_seconds)
            except TimeoutError:
                pass
            if disconnected.is_set() or not client.is_connected:
                record("disconnected", address=device.address, unexpected=True, notification_count=received)
                raise RuntimeError(f"Cube disconnected during observation after {received} notification(s).")
            LOG.info("Decoded %d moves.", move_count)

        record("observation_finished", notification_count=received, move_count=move_count)
        LOG.info("Received %d raw notification(s).", received)
        if request is None and received == 0:
            LOG.info("A quiet subscription is expected before MoYu protocol initialization.")
        record("disconnecting", address=device.address)

    record("disconnected", address=device.address, unexpected=False)
    LOG.info("Disconnected from %s.", device.address)


def positive_seconds(value):
    seconds = float(value)
    if not math.isfinite(seconds) or seconds <= 0:
        raise argparse.ArgumentTypeError("enter a finite number of seconds greater than zero")
    return seconds


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--scan-only", action="store_true", help="scan and print the cube advertisement only")
    mode.add_argument("--verify-protocol", action="store_true", help="check packet encryption offline")
    mode.add_argument("--cube-info", action="store_true", help="send one verified Cube Info request")
    mode.add_argument("--moves", action="store_true", help="initialize the cube and listen for moves and other packets")
    parser.add_argument("--scan-seconds", type=positive_seconds, default=10, help="scan duration (default 10)")
    parser.add_argument("--listen-seconds", type=positive_seconds, default=30, help="observation duration (default 30)")
    args = parser.parse_args()
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(message)s", datefmt="%H:%M:%S")

    now = datetime.now(timezone.utc)
    log_path = Path(__file__).resolve().parent / "logs" / f"ble-{now:%Y%m%dT%H%M%S.%fZ}.jsonl"
    try:
        log_path.parent.mkdir(exist_ok=True)
        with log_path.open("x", encoding="utf-8", buffering=1) as journal:
            LOG.info("JSONL log %s", log_path)

            def record(event, **details):
                entry = {
                    "event": event,
                    "timestamp_utc": datetime.now(timezone.utc).isoformat(),
                    "perf_counter_ns": time.perf_counter_ns(),
                    **details,
                }
                journal.write(json.dumps(entry) + "\n")

            try:
                if args.verify_protocol:
                    verified_cube_info_request()
                    record("protocol_verified", address=CUBE_ADDRESS)
                    LOG.info("Captured packet vectors and this cube's independent request check passed.")
                else:
                    asyncio.run(diagnose(args, record))
            except KeyboardInterrupt:
                record("interrupted")
                LOG.info("Interrupted by Ctrl+C.")
                return 130
            except Exception as error:
                record("error", error_type=type(error).__name__, message=str(error))
                if isinstance(error, ModuleNotFoundError) and error.name in {"bleak", "Crypto"}:
                    LOG.error("Run the diagnostic with uv as shown in README.md to install its dependencies.")
                else:
                    LOG.error("%s: %s", type(error).__name__, error)
                return 1
    except OSError as error:
        LOG.error("Could not save the JSONL log at %s: %s", log_path, error)
        return 1

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
