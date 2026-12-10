// Summaries of measured values: median, 95th percentile, maximum.

/** How a set of values is spread. */
export interface Distribution {
  count: number;
  p50: number;
  p95: number;
  max: number;
  mean: number;
}

/**
 * The value below which `fraction` of the sorted values fall, by the
 * nearest-rank method: always one of the values, never an interpolation.
 */
export function percentileOfSorted(sortedValues: readonly number[], fraction: number): number {
  if (sortedValues.length === 0) {
    return Number.NaN;
  }
  const rank = Math.ceil(fraction * sortedValues.length);
  const index = Math.min(sortedValues.length - 1, Math.max(0, rank - 1));
  return sortedValues[index] ?? Number.NaN;
}

/** The distribution of `values`, or `null` when there are none. */
export function distributionOf(values: readonly number[]): Distribution | null {
  const finite = values.filter((value) => Number.isFinite(value));
  if (finite.length === 0) {
    return null;
  }
  const sorted = [...finite].sort((first, second) => first - second);
  const total = sorted.reduce((sum, value) => sum + value, 0);
  return {
    count: sorted.length,
    p50: percentileOfSorted(sorted, 0.5),
    p95: percentileOfSorted(sorted, 0.95),
    max: sorted[sorted.length - 1] ?? Number.NaN,
    mean: total / sorted.length,
  };
}

/** A value rounded to `decimals` decimals, for reports people read. */
export function rounded(value: number, decimals = 2): number {
  const factor = 10 ** decimals;
  return Math.round(value * factor) / factor;
}

/** `distribution` with every number rounded, or `null`. */
export function roundedDistribution(distribution: Distribution | null, decimals = 2): Distribution | null {
  if (!distribution) {
    return null;
  }
  return {
    count: distribution.count,
    p50: rounded(distribution.p50, decimals),
    p95: rounded(distribution.p95, decimals),
    max: rounded(distribution.max, decimals),
    mean: rounded(distribution.mean, decimals),
  };
}
