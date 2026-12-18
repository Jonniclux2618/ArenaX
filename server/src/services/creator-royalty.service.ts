export const BPS_DENOMINATOR = 10_000n;
export const MAX_ROYALTY_BPS = 2_500n; // 25% hard cap

export interface RoyaltySplitInput {
  grossAmount: bigint;
  royaltyBps: bigint;
  platformFeeBps: bigint;
}

export interface RoyaltySplitResult {
  readonly grossAmount: bigint;
  readonly creatorRoyalty: bigint;
  readonly platformFee: bigint;
  readonly sellerProceeds: bigint;
}

export function computeRoyaltySplit(input: RoyaltySplitInput): RoyaltySplitResult {
  if (input.grossAmount < 0n) {
    throw new Error('grossAmount must be non-negative');
  }
  if (input.royaltyBps < 0n || input.royaltyBps > MAX_ROYALTY_BPS) {
    throw new Error(`royaltyBps must be between 0 and ${MAX_ROYALTY_BPS.toString()}`);
  }
  if (input.platformFeeBps < 0n || input.royaltyBps + input.platformFeeBps > BPS_DENOMINATOR) {
    throw new Error('Combined royalty and platform fee basis points cannot exceed 10000');
  }

  const creatorRoyalty = (input.grossAmount * input.royaltyBps) / BPS_DENOMINATOR;
  const platformFee = (input.grossAmount * input.platformFeeBps) / BPS_DENOMINATOR;
  const sellerProceeds = input.grossAmount - creatorRoyalty - platformFee;

  return Object.freeze({
    grossAmount: input.grossAmount,
    creatorRoyalty,
    platformFee,
    sellerProceeds,
  });
}
