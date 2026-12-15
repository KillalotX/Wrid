"""The documented 20-byte MoYu V10 AI packet codec."""

from Crypto.Cipher import AES


ROOT_KEY = bytes.fromhex("15773a5c670e2d1f17672a139b675257")
ROOT_IV = bytes.fromhex("11232625862a2c3b55067f317e672157")
CUBE_INFO_REQUEST = b"\xa1" + bytes(19)
PACKET_LENGTH = 20
MOVE_NAMES = ("F", "F'", "B", "B'", "U", "U'", "D", "D'", "L", "L'", "R", "R'")


class CubeCodec:
    def __init__(self, address):
        parts = address.split(":")
        if len(parts) != 6 or any(len(part) != 2 for part in parts):
            raise ValueError("Expected a six-byte Bluetooth address")
        salt = bytes.fromhex("".join(reversed(parts)))
        self.key = self._derive(ROOT_KEY, salt)
        self.iv = self._derive(ROOT_IV, salt)

    @staticmethod
    def _derive(root, salt):
        return bytes((base + extra) % 255 for base, extra in zip(root, salt)) + root[len(salt):]

    def encrypt(self, packet):
        if len(packet) != PACKET_LENGTH:
            raise ValueError("Expected a 20-byte MoYu packet")
        first = AES.new(self.key, AES.MODE_CBC, self.iv).encrypt(packet[:16])
        tail = AES.new(self.key, AES.MODE_CBC, self.iv).encrypt(first[4:] + packet[16:])
        return first[:4] + tail

    def decrypt(self, packet):
        if len(packet) != PACKET_LENGTH:
            raise ValueError("Expected a 20-byte MoYu packet")
        tail = AES.new(self.key, AES.MODE_CBC, self.iv).decrypt(packet[4:])
        first = AES.new(self.key, AES.MODE_CBC, self.iv).decrypt(packet[:4] + tail[:12])
        return first + tail[12:]


def verify_codec():
    # Captured V10 AI traffic published in moyu_v10_rescue's test_crypto_vectors.py.
    reference = CubeCodec("CF:30:16:01:8D:D8")
    vectors = (
        ("a122f98160bbe096530201020b63e28000000000", "4dab5c0067622b1411f9035f3ffeee5c6c17ce52"),
        ("a444000000000000000000000000000000000000", "da2deeb808f2a2914f6a9e8fbdd72e79d7f55f37"),
        ("a50129008e008c00640062000142504000000000", "0accdc5479f701b0546094b6976ade0071c87319"),
    )
    for plaintext_hex, ciphertext_hex in vectors:
        plaintext = bytes.fromhex(plaintext_hex)
        ciphertext = bytes.fromhex(ciphertext_hex)
        if reference.encrypt(plaintext) != ciphertext or reference.decrypt(ciphertext) != plaintext:
            raise RuntimeError("The MoYu codec failed an independent captured-packet check")


def decode_move_history(packet):
    """Return the counter and five move slots in newest-first order."""
    if len(packet) != PACKET_LENGTH or packet[0] != 0xA5:
        raise ValueError("Expected a 20-byte MoYu move packet")
    packed_moves = int.from_bytes(packet[12:16], "big")
    history = []
    for index in range(5):
        code = (packed_moves >> (27 - 5 * index)) & 0x1F
        offset = 1 + 2 * index
        history.append({
            "code": code,
            "move": MOVE_NAMES[code] if code < len(MOVE_NAMES) else None,
            "cube_interval_ms": int.from_bytes(packet[offset:offset + 2], "big"),
        })
    return packet[11], history
