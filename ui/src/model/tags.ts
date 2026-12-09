// The tag colours an item can have. The backend keeps any text as a tag's
// colour; these are the seven Phyle offers, saved by their ids.

export type TagColor = 'red' | 'orange' | 'yellow' | 'green' | 'blue' | 'purple' | 'gray';

export const TAG_COLORS: readonly { readonly id: TagColor; readonly label: string }[] = [
  { id: 'red', label: 'Red' },
  { id: 'orange', label: 'Orange' },
  { id: 'yellow', label: 'Yellow' },
  { id: 'green', label: 'Green' },
  { id: 'blue', label: 'Blue' },
  { id: 'purple', label: 'Purple' },
  { id: 'gray', label: 'Gray' },
];

/** The utility that fills a dot, stripe or swatch with each colour, written out so Tailwind sees it. */
const FILLS: Record<TagColor, string> = {
  red: 'bg-tag-red',
  orange: 'bg-tag-orange',
  yellow: 'bg-tag-yellow',
  green: 'bg-tag-green',
  blue: 'bg-tag-blue',
  purple: 'bg-tag-purple',
  gray: 'bg-tag-gray',
};

/** The utility that colours an icon or text with each colour, written out so Tailwind sees it. */
const TEXTS: Record<TagColor, string> = {
  red: 'text-tag-red',
  orange: 'text-tag-orange',
  yellow: 'text-tag-yellow',
  green: 'text-tag-green',
  blue: 'text-tag-blue',
  purple: 'text-tag-purple',
  gray: 'text-tag-gray',
};

export function isTagColor(value: unknown): value is TagColor {
  return typeof value === 'string' && Object.hasOwn(FILLS, value);
}

/**
 * The fill for a tag's colour; a colour Phyle doesn't offer, saved by
 * another tool, shows as gray. Null for no tag.
 */
export function tagFill(color: string | null | undefined): string | null {
  if (color === null || color === undefined || color === '') {
    return null;
  }
  return isTagColor(color) ? FILLS[color] : FILLS.gray;
}

/** The text colour for a tag's colour, as `tagFill` gives its fill. Null for no tag. */
export function tagText(color: string | null | undefined): string | null {
  if (color === null || color === undefined || color === '') {
    return null;
  }
  return isTagColor(color) ? TEXTS[color] : TEXTS.gray;
}

/** The colour's name, for labels and screen readers. */
export function tagLabel(color: string | null | undefined): string {
  if (color === null || color === undefined || color === '') {
    return 'No tag';
  }
  return TAG_COLORS.find((tag) => tag.id === color)?.label ?? color;
}
