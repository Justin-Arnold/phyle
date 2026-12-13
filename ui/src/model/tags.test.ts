import { describe, expect, it } from 'vitest';
import { isTagColor, TAG_COLORS, tagFill, tagLabel, tagText } from './tags';

describe('tags', () => {
  it('offers seven colours', () => {
    expect(TAG_COLORS.map((tag) => tag.id)).toEqual(['red', 'orange', 'yellow', 'green', 'blue', 'purple', 'gray']);
  });

  it('fills each colour with its token, an unknown one with gray, and no tag with nothing', () => {
    expect(tagFill('blue')).toBe('bg-tag-blue');
    expect(tagFill('#ff0000')).toBe('bg-tag-gray');
    expect(tagFill(null)).toBeNull();
    expect(tagFill('')).toBeNull();
  });

  it('names the colours', () => {
    expect(tagLabel('purple')).toBe('Purple');
    expect(tagLabel('teal')).toBe('teal');
    expect(tagLabel(null)).toBe('No tag');
  });

  it('knows its own colours only', () => {
    expect(isTagColor('red')).toBe(true);
    expect(isTagColor('toString')).toBe(false);
    expect(isTagColor(3)).toBe(false);
  });

  it('colours text with each colour’s token, an unknown one with gray, and no tag with nothing', () => {
    expect(tagText('green')).toBe('text-tag-green');
    expect(tagText('#ff0000')).toBe('text-tag-gray');
    expect(tagText('')).toBeNull();
  });
});
