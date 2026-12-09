//! ECDSA P-256 signature checks for signed releases (`SHA256SUMS.sig`). Verifying handles nothing secret, so it is
//! written for clarity, not constant time. Numbers are four 64-bit limbs, least significant first.

use std::cmp::Ordering;

type U256 = [u64; 4];

const P: U256 = [0xFFFF_FFFF_FFFF_FFFF, 0x0000_0000_FFFF_FFFF, 0x0000_0000_0000_0000, 0xFFFF_FFFF_0000_0001];
const N: U256 = [0xF3B9_CAC2_FC63_2551, 0xBCE6_FAAD_A717_9E84, 0xFFFF_FFFF_FFFF_FFFF, 0xFFFF_FFFF_0000_0000];
const B: U256 = [0x3BCE_3C3E_27D2_604B, 0x651D_06B0_CC53_B0F6, 0xB3EB_BD55_7698_86BC, 0x5AC6_35D8_AA3A_93E7];
const GX: U256 = [0xF4A1_3945_D898_C296, 0x7703_7D81_2DEB_33A0, 0xF8BC_E6E5_63A4_40F2, 0x6B17_D1F2_E12C_4247];
const GY: U256 = [0xCBB6_4068_37BF_51F5, 0x2BCE_3357_6B31_5ECE, 0x8EE7_EB4A_7C0F_9E16, 0x4FE3_42E2_FE1A_7F9B];
const ZERO: U256 = [0; 4];
const ONE: U256 = [1, 0, 0, 0];

fn from_be(bytes: &[u8; 32]) -> U256 {
    let mut out = ZERO;
    for (limb, chunk) in out.iter_mut().zip(bytes.as_chunks::<8>().0.iter().rev()) {
        *limb = u64::from_be_bytes(*chunk);
    }
    out
}

fn compare(a: &U256, b: &U256) -> Ordering {
    a.iter().rev().cmp(b.iter().rev())
}

fn is_zero(a: &U256) -> bool {
    *a == ZERO
}

fn add(a: &U256, b: &U256) -> (U256, bool) {
    let mut out = ZERO;
    let mut carry = false;
    for i in 0..4 {
        let (sum, first) = a[i].overflowing_add(b[i]);
        let (sum, second) = sum.overflowing_add(u64::from(carry));
        out[i] = sum;
        carry = first || second;
    }
    (out, carry)
}

fn sub(a: &U256, b: &U256) -> (U256, bool) {
    let mut out = ZERO;
    let mut borrow = false;
    for i in 0..4 {
        let (difference, first) = a[i].overflowing_sub(b[i]);
        let (difference, second) = difference.overflowing_sub(u64::from(borrow));
        out[i] = difference;
        borrow = first || second;
    }
    (out, borrow)
}

/// `a + b` mod `m`, both below `m`
fn add_mod(a: &U256, b: &U256, m: &U256) -> U256 {
    let (sum, carry) = add(a, b);
    if carry || compare(&sum, m) != Ordering::Less { sub(&sum, m).0 } else { sum }
}

/// `a - b` mod `m`, both below `m`
fn sub_mod(a: &U256, b: &U256, m: &U256) -> U256 {
    let (difference, borrow) = sub(a, b);
    if borrow { add(&difference, m).0 } else { difference }
}

/// `a * b` mod `m`: the 512-bit product, then binary long division by `m`
fn mul_mod(a: &U256, b: &U256, m: &U256) -> U256 {
    let mut wide = [0u64; 8];
    for i in 0..4 {
        let mut carry = 0u128;
        for j in 0..4 {
            let at = u128::from(wide[i + j]) + u128::from(a[i]) * u128::from(b[j]) + carry;
            wide[i + j] = at as u64;
            carry = at >> 64;
        }
        wide[i + 4] = carry as u64;
    }
    let mut rest = ZERO;
    for bit in (0..512).rev() {
        // rest < m, so 2 * rest + 1 < 2m and one subtraction brings it back; past 2^256 the wrap gives the same answer
        let overflow = rest[3] >> 63 == 1;
        for i in (1..4).rev() {
            rest[i] = (rest[i] << 1) | (rest[i - 1] >> 63);
        }
        rest[0] = (rest[0] << 1) | ((wide[bit / 64] >> (bit % 64)) & 1);
        if overflow || compare(&rest, m) != Ordering::Less {
            rest = sub(&rest, m).0;
        }
    }
    rest
}

fn pow_mod(base: &U256, exponent: &U256, m: &U256) -> U256 {
    let mut out = ONE;
    for bit in (0..256).rev() {
        out = mul_mod(&out, &out, m);
        if (exponent[bit / 64] >> (bit % 64)) & 1 == 1 {
            out = mul_mod(&out, base, m);
        }
    }
    out
}

/// `1 / a` mod a prime `m`, by Fermat: `a^(m-2)`
fn inverse(a: &U256, m: &U256) -> U256 {
    pow_mod(a, &sub(m, &[2, 0, 0, 0]).0, m)
}

/// A point in Jacobian coordinates (x / z², y / z³). `z == 0` is the point at infinity.
#[derive(Clone, Copy)]
struct Point {
    x: U256,
    y: U256,
    z: U256,
}

const INFINITY: Point = Point { x: ONE, y: ONE, z: ZERO };

fn fp_mul(a: &U256, b: &U256) -> U256 {
    mul_mod(a, b, &P)
}

fn fp_add(a: &U256, b: &U256) -> U256 {
    add_mod(a, b, &P)
}

fn fp_sub(a: &U256, b: &U256) -> U256 {
    sub_mod(a, b, &P)
}

fn small(k: u64, a: &U256) -> U256 {
    fp_mul(&[k, 0, 0, 0], a)
}

/// Doubling for curves with a = -3 (dbl-2001-b)
fn double(point: &Point) -> Point {
    if is_zero(&point.z) || is_zero(&point.y) {
        return INFINITY;
    }
    let delta = fp_mul(&point.z, &point.z);
    let gamma = fp_mul(&point.y, &point.y);
    let beta = fp_mul(&point.x, &gamma);
    let alpha = small(3, &fp_mul(&fp_sub(&point.x, &delta), &fp_add(&point.x, &delta)));
    let x = fp_sub(&fp_mul(&alpha, &alpha), &small(8, &beta));
    let yz = fp_add(&point.y, &point.z);
    let z = fp_sub(&fp_sub(&fp_mul(&yz, &yz), &gamma), &delta);
    let y = fp_sub(&fp_mul(&alpha, &fp_sub(&small(4, &beta), &x)), &small(8, &fp_mul(&gamma, &gamma)));
    Point { x, y, z }
}

/// General addition (add-2007-bl), doubling when both are the same point
fn add_points(a: &Point, b: &Point) -> Point {
    if is_zero(&a.z) {
        return *b;
    }
    if is_zero(&b.z) {
        return *a;
    }
    let z1z1 = fp_mul(&a.z, &a.z);
    let z2z2 = fp_mul(&b.z, &b.z);
    let u1 = fp_mul(&a.x, &z2z2);
    let u2 = fp_mul(&b.x, &z1z1);
    let s1 = fp_mul(&fp_mul(&a.y, &b.z), &z2z2);
    let s2 = fp_mul(&fp_mul(&b.y, &a.z), &z1z1);
    let h = fp_sub(&u2, &u1);
    let r = small(2, &fp_sub(&s2, &s1));
    if is_zero(&h) {
        return if is_zero(&r) { double(a) } else { INFINITY };
    }
    let i = {
        let twice = small(2, &h);
        fp_mul(&twice, &twice)
    };
    let j = fp_mul(&h, &i);
    let v = fp_mul(&u1, &i);
    let x = fp_sub(&fp_sub(&fp_mul(&r, &r), &j), &small(2, &v));
    let y = fp_sub(&fp_mul(&r, &fp_sub(&v, &x)), &small(2, &fp_mul(&s1, &j)));
    let zz = fp_add(&a.z, &b.z);
    let z = fp_mul(&fp_sub(&fp_sub(&fp_mul(&zz, &zz), &z1z1), &z2z2), &h);
    Point { x, y, z }
}

fn multiply(k: &U256, point: &Point) -> Point {
    let mut out = INFINITY;
    for bit in (0..256).rev() {
        out = double(&out);
        if (k[bit / 64] >> (bit % 64)) & 1 == 1 {
            out = add_points(&out, point);
        }
    }
    out
}

/// x mod p of an affine point, None at infinity
fn affine_x(point: &Point) -> Option<U256> {
    if is_zero(&point.z) {
        return None;
    }
    let zz = fp_mul(&point.z, &point.z);
    Some(fp_mul(&point.x, &inverse(&zz, &P)))
}

/// Whether (x, y) is on the curve, y² = x³ - 3x + b
fn on_curve(x: &U256, y: &U256) -> bool {
    if compare(x, &P) != Ordering::Less || compare(y, &P) != Ordering::Less {
        return false;
    }
    let right = fp_add(&fp_sub(&fp_mul(&fp_mul(x, x), x), &small(3, x)), &B);
    fp_mul(y, y) == right
}

/// The (r, s) of a DER-encoded ECDSA signature, as OpenSSL writes it
fn der_signature(der: &[u8]) -> Option<(U256, U256)> {
    let (&tag, rest) = der.split_first()?;
    let (&length, rest) = rest.split_first()?;
    if tag != 0x30 || usize::from(length) != rest.len() || length >= 0x80 {
        return None;
    }
    let integer = |bytes: &[u8]| -> Option<(U256, usize)> {
        let (&tag, rest) = bytes.split_first()?;
        let (&length, rest) = rest.split_first()?;
        let value = rest.get(..usize::from(length))?;
        if tag != 0x02 || value.is_empty() {
            return None;
        }
        let digits = &value[value.iter().take_while(|&&byte| byte == 0).count()..];
        if digits.len() > 32 {
            return None;
        }
        let mut padded = [0u8; 32];
        padded[32 - digits.len()..].copy_from_slice(digits);
        Some((from_be(&padded), 2 + value.len()))
    };
    let (r, used) = integer(rest)?;
    let (s, used_too) = integer(&rest[used..])?;
    (used + used_too == rest.len()).then_some((r, s))
}

/// Whether `signature` (DER, as `openssl dgst -sha256 -sign` writes it) signs `message` under `public_key`, an
/// uncompressed point: 0x04, then x and y, 32 bytes each
pub fn verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Some((&0x04, coordinates)) = public_key.split_first() else { return false };
    let Some((x, y)) = coordinates.split_first_chunk::<32>().and_then(|(x, y)| Some((x, <&[u8; 32]>::try_from(y).ok()?))) else {
        return false;
    };
    let (qx, qy) = (from_be(x), from_be(y));
    if !on_curve(&qx, &qy) {
        return false;
    }
    let Some((r, s)) = der_signature(signature) else { return false };
    let below_n = |value: &U256| !is_zero(value) && compare(value, &N) == Ordering::Less;
    if !below_n(&r) || !below_n(&s) {
        return false;
    }
    let mut e = from_be(&crate::sha256::digest(message));
    if compare(&e, &N) != Ordering::Less {
        e = sub(&e, &N).0;
    }
    let w = inverse(&s, &N);
    let u1 = mul_mod(&e, &w, &N);
    let u2 = mul_mod(&r, &w, &N);
    let generator = Point { x: GX, y: GY, z: ONE };
    let key = Point { x: qx, y: qy, z: ONE };
    let sum = add_points(&multiply(&u1, &generator), &multiply(&u2, &key));
    let Some(x) = affine_x(&sum) else { return false };
    let v = if compare(&x, &N) != Ordering::Less { sub(&x, &N).0 } else { x };
    v == r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_constants_hold_together() {
        assert!(on_curve(&GX, &GY), "the generator is on the curve");
        let generator = Point { x: GX, y: GY, z: ONE };
        assert!(is_zero(&multiply(&N, &generator).z), "n times the generator is the point at infinity");
        let two = affine_x(&double(&generator)).unwrap();
        assert_eq!(two, affine_x(&add_points(&generator, &generator)).unwrap(), "adding a point to itself doubles it");
        let three = affine_x(&add_points(&double(&generator), &generator)).unwrap();
        assert_eq!(three, affine_x(&multiply(&[3, 0, 0, 0], &generator)).unwrap());
    }

    #[test]
    fn arithmetic_wraps_at_the_modulus() {
        let p_minus_one = sub(&P, &ONE).0;
        assert_eq!(add_mod(&p_minus_one, &ONE, &P), ZERO);
        assert_eq!(sub_mod(&ZERO, &ONE, &P), p_minus_one);
        assert_eq!(mul_mod(&p_minus_one, &p_minus_one, &P), ONE, "(-1)² is 1");
        let seven = [7, 0, 0, 0];
        assert_eq!(mul_mod(&inverse(&seven, &N), &seven, &N), ONE);
    }

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect()
    }

    /// A throwaway key and signatures made by `openssl dgst -sha256 -sign` over [`message`]`(1..=6)`
    const KEY: &str = "04255b34d8e0635fc12d885182897d17baa9c1ca9f178984ac2e3f2e34f7cce159cbe533fe5fc283bb575372507cd1f02ada50b5031a41a2ef24f5bdc80e47417b";
    const SIGNATURES: [&str; 6] = [
        "3046022100ef94cbc68210f3db977578094d62ecdccdc68fca277717a40f1a672515c71eb60221008f4f42e6cfab7158549e157336d7a44adfcb85d02e4980d640ad562336fc768d",
        "3045022100e5991ad02b4f35bd478520fcd02d89409fd7d18a9cd8dcc8e9a44c50f3779780022057d3b5673e81e2d0d88b18b2ed81223996654f6a1de9bc31206741151933a5bf",
        "3045022100b7f6cbda1dfae6b27ddc5ff70df06744105059a9d1f893bc40bf0fe4858f026a022052ad6dcebdb746d01dff043376697425010618cf40fcade44916a8ce13c23e9b",
        "3046022100d83a0a8f4bbf3b2ccc3d7175ffea08e2a6d9f825d6fdf036ee6ee9dabcb40462022100d87da5749ace694801938fd42f37a386997d746ce04b89bbddd92725fecba15a",
        "3044022018c37c500e2f514a64f15da5115849477d000cc058bee7962d1f65e7484f0606022021de950f86d0257e278b26a44339fd7389632f88c7c5cf95ffe3861719226511",
        "30440220326af98187aced1fc723e86cf74e24c59dfaf28dc958941ef489e61c84a425ab022046f155db13e3877a4efa414015bd60d23e4f45aab0a78b409d2aa715af1b85d7",
    ];

    fn message(number: usize) -> String {
        format!("abc123  endcord.dll\nmessage {number}\n")
    }

    #[test]
    fn signatures_made_by_openssl_verify_and_nothing_else_does() {
        let key = bytes(KEY);
        for (index, signature) in SIGNATURES.iter().enumerate() {
            let message = message(index + 1);
            let signature = bytes(signature);
            assert!(verify(&key, message.as_bytes(), &signature), "signature {} verifies", index + 1);
            // A verify takes a while in a debug build, so the tampered ones are tried on two
            if index >= 2 {
                continue;
            }
            assert!(!verify(&key, format!("{message} ").as_bytes(), &signature), "not over another message");
            let other = self::message((index + 1) % 6 + 1);
            assert!(!verify(&key, other.as_bytes(), &signature), "not over another signed message");
            let mut flipped = signature.clone();
            let last = flipped.len() - 1;
            flipped[last] ^= 1;
            assert!(!verify(&key, message.as_bytes(), &flipped), "not with a bit of s changed");
        }
        let mut wrong_key = key.clone();
        wrong_key[64] ^= 1;
        assert!(!verify(&wrong_key, message(1).as_bytes(), &bytes(SIGNATURES[0])), "not under a point off the curve");
    }

    #[test]
    fn a_malformed_signature_or_key_is_refused() {
        assert!(der_signature(&[0x30, 0x06, 0x02, 0x01, 0x01, 0x02, 0x01, 0x02]).is_some());
        assert!(der_signature(&[0x30, 0x07, 0x02, 0x01, 0x01, 0x02, 0x01, 0x02]).is_none(), "the length is off");
        assert!(der_signature(&[0x30, 0x06, 0x02, 0x01, 0x01, 0x02, 0x01]).is_none());
        assert!(der_signature(&[]).is_none());
        assert!(!verify(&[0x04; 65], b"x", &[0x30, 0x06, 0x02, 0x01, 0x01, 0x02, 0x01, 0x02]), "not a point on the curve");
        assert!(!verify(&[], b"x", &[]));
    }
}
