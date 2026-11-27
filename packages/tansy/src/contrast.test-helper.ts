/** An 8-bit sRGB colour with alpha, as the wire carries it. */
export type Rgba = readonly [number, number, number, number];

/**
 * `top` drawn at `opacity` over the opaque `bottom`: what a pixel shows, unrounded and
 * opaque.
 */
export function over(top: Rgba, bottom: Rgba, opacity = 1): Rgba {
  const alpha = (top[3] / 255) * opacity;
  const mix = (index: 0 | 1 | 2) =>
    top[index] * alpha + bottom[index] * (1 - alpha);
  return [mix(0), mix(1), mix(2), 255];
}

/** WCAG relative luminance of an opaque sRGB colour. */
function luminance(color: Rgba): number {
  const channel = (value: number) => {
    const unit = value / 255;
    return unit <= 0.04045 ? unit / 12.92 : ((unit + 0.055) / 1.055) ** 2.4;
  };
  return (
    0.2126 * channel(color[0]) +
    0.7152 * channel(color[1]) +
    0.0722 * channel(color[2])
  );
}

/** The WCAG contrast ratio of two opaque colours, at least 1. */
export function contrast(first: Rgba, second: Rgba): number {
  const [lighter, darker] = [luminance(first), luminance(second)].sort(
    (left, right) => right - left,
  );
  return ((lighter ?? 0) + 0.05) / ((darker ?? 0) + 0.05);
}
