/** What a preview found out about its file, for the details. */
export interface Measured {
  readonly width?: number;
  readonly height?: number;
  readonly duration?: number;
  readonly lines?: number;
  readonly truncated?: boolean;
}
