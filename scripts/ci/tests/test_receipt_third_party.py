"""Verify a receipt of Accipiter with a JWS and Ed25519 implementation of its own (RCP-6.3).

The reproduction gate of TST-2.9 asks that a receipt verify with the published key and a JWS
implementation other than the signer's. This test uses only the Python standard library: the
Ed25519 verification is the reference code of RFC 8032, section 6, and the JWS is read as RFC 7515,
section 7.1, says. The receipt and the keys are `fixtures/receipt/`, which the Rust test
`crates/accipiter-receipt/tests/third_party.rs` reproduces byte for byte from the signer.
"""
import base64
import hashlib
import json
import unittest

from fixtures import fixture

P = 2**255 - 19
Q = 2**252 + 27742317777372353535851937790883648493
D = -121665 * pow(121666, P - 2, P) % P
SQRT_MINUS_ONE = pow(2, (P - 1) // 4, P)


def recover_x(y, sign):
    """The x coordinate of the point with `y` and the sign bit `sign`, or None (RFC 8032, 5.1.3)."""
    if y >= P:
        return None
    x2 = (y * y - 1) * pow(D * y * y + 1, P - 2, P)
    if x2 == 0:
        return None if sign else 0
    x = pow(x2, (P + 3) // 8, P)
    if (x * x - x2) % P != 0:
        x = x * SQRT_MINUS_ONE % P
    if (x * x - x2) % P != 0:
        return None
    return P - x if (x & 1) != sign else x


BASE_Y = 4 * pow(5, P - 2, P) % P
BASE = (recover_x(BASE_Y, 0), BASE_Y, 1, recover_x(BASE_Y, 0) * BASE_Y % P)


def add(left, right):
    """The sum of two points in extended coordinates."""
    a = (left[1] - left[0]) * (right[1] - right[0]) % P
    b = (left[1] + left[0]) * (right[1] + right[0]) % P
    c = 2 * left[3] * right[3] * D % P
    d = 2 * left[2] * right[2] % P
    e, f, g, h = b - a, d - c, d + c, b + a
    return (e * f, g * h, f * g, e * h)


def multiply(scalar, point):
    """The point `scalar` times `point`."""
    result = (0, 1, 1, 0)
    while scalar > 0:
        if scalar & 1:
            result = add(result, point)
        point = add(point, point)
        scalar >>= 1
    return result


def equal(left, right):
    """Whether two points in extended coordinates are the same point."""
    return ((left[0] * right[2] - right[0] * left[2]) % P == 0
            and (left[1] * right[2] - right[1] * left[2]) % P == 0)


def decompress(encoded):
    """The point of a 32-byte encoding, or None."""
    if len(encoded) != 32:
        return None
    y = int.from_bytes(encoded, "little")
    sign, y = y >> 255, y & ((1 << 255) - 1)
    x = recover_x(y, sign)
    return None if x is None else (x, y, 1, x * y % P)


def ed25519_verify(public, message, signature):
    """Whether `signature` is an Ed25519 signature of `message` by `public` (RFC 8032, 5.1.7)."""
    if len(public) != 32 or len(signature) != 64:
        return False
    key, point = decompress(public), decompress(signature[:32])
    scalar = int.from_bytes(signature[32:], "little")
    if key is None or point is None or scalar >= Q:
        return False
    digest = hashlib.sha512(signature[:32] + public + message).digest()
    hashed = int.from_bytes(digest, "little") % Q
    return equal(multiply(scalar, BASE), add(point, multiply(hashed, key)))


def base64url(text):
    """The bytes of base64url text without padding."""
    return base64.urlsafe_b64decode(text + "=" * (-len(text) % 4))


def verify_jws(compact, keys):
    """The payload of the compact JWS `compact` when it verifies with a key of the JWKS `keys`."""
    header_text, payload_text, signature_text = compact.split(".")
    header = json.loads(base64url(header_text))
    if header.get("alg") != "EdDSA" or header.get("typ") != "accipiter-receipt+jws":
        raise ValueError("not a receipt header")
    key = next(key for key in keys["keys"] if key["kid"] == header["kid"])
    if key["kty"] != "OKP" or key["crv"] != "Ed25519":
        raise ValueError("not an Ed25519 key")
    signing_input = f"{header_text}.{payload_text}".encode("ascii")
    if not ed25519_verify(base64url(key["x"]), signing_input, base64url(signature_text)):
        raise ValueError("bad signature")
    return json.loads(base64url(payload_text))


class ThirdPartyVerificationTests(unittest.TestCase):
    """A receipt of Accipiter verifies with this implementation and the published keys."""

    def setUp(self):
        self.receipt = fixture("receipt", "receipt.jws").read_text(encoding="ascii").strip()
        self.keys = json.loads(fixture("receipt", "keys.json").read_text(encoding="utf-8"))

    def rcp_6_3_the_implementation_follows_rfc_8032_test_1(self):
        """The signature of the empty message of RFC 8032, section 7.1, test 1, verifies."""
        public = bytes.fromhex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
        signature = bytes.fromhex(
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155"
            "5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
        )
        self.assertTrue(ed25519_verify(public, b"", signature))
        self.assertFalse(ed25519_verify(public, b"x", signature))

    def rcp_6_3_a_receipt_verifies_with_the_published_key(self):
        """Test case 2 of `levels-and-functions.md`: a valid signature with the published key."""
        payload = verify_jws(self.receipt, self.keys)
        self.assertEqual(payload["contract"], "accipiter.receipt")
        self.assertEqual(payload["receipt_id"], "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b")

    def rcp_6_3_a_receipt_altered_by_one_character_does_not_verify(self):
        """Changing one symbol of the payload breaks the signature."""
        header, payload, signature = self.receipt.split(".")
        symbol = "B" if payload[10] == "A" else "A"
        altered = ".".join([header, payload[:10] + symbol + payload[11:], signature])
        with self.assertRaises(ValueError):
            verify_jws(altered, self.keys)


if __name__ == "__main__":
    unittest.main()
