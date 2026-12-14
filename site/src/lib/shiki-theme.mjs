// A Shiki theme in the app's palette: Nord's colours on neutral grey (Gneiss).
export const shikiTheme = {
	name: 'phyle-gneiss',
	type: 'dark',
	colors: {
		'editor.background': '#161616',
		'editor.foreground': '#d8dee9',
	},
	settings: [
		{ settings: { foreground: '#d8dee9', background: '#161616' } },
		{ scope: ['comment', 'punctuation.definition.comment'], settings: { foreground: '#a2a2a2', fontStyle: 'italic' } },
		{ scope: ['string', 'string.quoted', 'string.unquoted.path'], settings: { foreground: '#a3be8c' } },
		{ scope: ['constant.numeric', 'constant.language'], settings: { foreground: '#b48ead' } },
		{ scope: ['keyword', 'storage', 'keyword.operator.assignment'], settings: { foreground: '#81a1c1' } },
		{ scope: ['entity.name.function', 'support.function', 'entity.name.command'], settings: { foreground: '#88c0d0' } },
		{ scope: ['variable', 'variable.other', 'meta.attribute-set', 'entity.other.attribute-name'], settings: { foreground: '#8fbcbb' } },
		{ scope: ['variable.parameter', 'constant.other.option'], settings: { foreground: '#ebcb8b' } },
		{ scope: ['punctuation', 'meta.brace'], settings: { foreground: '#c0c5ce' } },
	],
};
