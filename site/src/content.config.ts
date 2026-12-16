import { defineCollection } from 'astro:content';
import { docsLoader } from '@astrojs/starlight/loaders';
import { docsSchema } from '@astrojs/starlight/schema';

// Release snapshots declare their own slugs. The working copy is Preview.
const loader = docsLoader({
	generateId({ data, entry }) {
		if (typeof data.slug === 'string') return data.slug;
		return entry.replace(/^docs\//, 'docs/preview/').replace(/(\/index)?\.mdx?$/, '');
	},
});

export const collections = {
	docs: defineCollection({ loader, schema: docsSchema() }),
};
