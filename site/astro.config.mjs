import { defineConfig } from 'astro/config';

const address = new URL('https://phyle.lab118.xyz/');

export default defineConfig({
  site: address.origin,
  base: address.pathname,
  trailingSlash: 'always',
  output: 'static',
});
