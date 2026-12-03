// The Ed25519 point checks the runner makes and Node's crypto does not. The runner
// (dekto-updates, ed25519-dalek 2.2 over curve25519-dalek 4.1) refuses a key that does not
// decompress or has small order, and verifies with `verify_strict`, which also refuses a
// small-order R. Node's Ed25519 is cofactorless and checks neither. This is plain BigInt
// arithmetic over the curve, run on a few public bytes, never on a secret.

/** The field prime, 2^255 - 19. */
const P = 2n ** 255n - 19n;

function mod(value: bigint): bigint {
  const rest = value % P;
  return rest < 0n ? rest + P : rest;
}

function power(base: bigint, exponent: bigint): bigint {
  let result = 1n;
  let square = mod(base);
  for (let rest = exponent; rest > 0n; rest >>= 1n) {
    if (rest & 1n) result = mod(result * square);
    square = mod(square * square);
  }
  return result;
}

/** The inverse of a non-zero field element, by Fermat. */
function inverse(value: bigint): bigint {
  return power(value, P - 2n);
}

/** The curve constant d = -121665 / 121666. */
const D = mod(-121_665n * inverse(121_666n));

/** A square root of -1. */
const SQRT_M1 = power(2n, (P - 1n) / 4n);

interface Point {
  readonly x: bigint;
  readonly y: bigint;
}

/**
 * The point `bytes` encode, as curve25519-dalek's `CompressedEdwardsY::decompress` reads
 * them: y is the low 255 bits, reduced (so y and y + p name the same point), and the top
 * bit picks the sign of x, also when x is 0. `null` when no x solves the curve equation.
 */
function decompress(bytes: Uint8Array): Point | null {
  let encoded = 0n;
  for (let index = bytes.length - 1; index >= 0; index--)
    encoded = (encoded << 8n) | BigInt(bytes[index] ?? 0);
  const y = mod(encoded & (2n ** 255n - 1n));
  const negative = encoded >> 255n === 1n;
  // -x² + y² = 1 + d·x²·y², so x² = (y² - 1) / (d·y² + 1); the denominator is never 0.
  const square = mod((y * y - 1n) * inverse(D * y * y + 1n));
  let x = power(square, (P + 3n) / 8n);
  if (mod(x * x) !== square) x = mod(x * SQRT_M1);
  if (mod(x * x) !== square) return null;
  // The non-negative root (even, as a canonical element), negated by the sign bit.
  if (x & 1n) x = mod(-x);
  return { x: negative ? mod(-x) : x, y };
}

/** The sum of two points, by the twisted Edwards addition law, complete on this curve. */
function add(left: Point, right: Point): Point {
  const product = mod(D * left.x * right.x * left.y * right.y);
  return {
    x: mod((left.x * right.y + left.y * right.x) * inverse(mod(1n + product))),
    y: mod((left.y * right.y + left.x * right.x) * inverse(mod(1n - product))),
  };
}

/**
 * The runner's class of the 32 bytes of an Ed25519 point: `"not a point"` when they do not
 * decompress, `"weak"` when the point has small order (eight times it is the identity),
 * otherwise `"point"`.
 */
export function pointClass(
  bytes: Uint8Array,
): "point" | "weak" | "not a point" {
  const point = decompress(bytes);
  if (point === null) return "not a point";
  let multiple = point;
  for (let doubling = 0; doubling < 3; doubling++)
    multiple = add(multiple, multiple);
  return multiple.x === 0n && multiple.y === 1n ? "weak" : "point";
}
