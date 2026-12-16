<script setup vapor lang="ts">
import { useChangelog } from '@/stores/changelog';
import { compareVersions, releaseDate, siteUrl } from '../../../../changelog/model';
import license from '../../../../LICENSE?raw';
import notice from '../../../../NOTICE?raw';
import { bundle } from '../../../../src-tauri/tauri.conf.json';

const log = useChangelog();
const terms = notice + '\n' + license;

function expanded(version: string, index: number): boolean {
  return log.readingSince ? compareVersions(version, log.readingSince) > 0 : index === 0;
}
</script>

<template>
  <div class="py-3 text-base text-fg">
    <p class="text-xl font-semibold">
      Phyle
    </p>
    <p
      v-if="log.version"
      class="mt-1 text-sm text-fg-muted"
    >
      Version {{ log.version }}
    </p>
    <p class="mt-1 text-sm text-fg-muted select-text">
      {{ bundle.copyright }} · GNU GPLv3 only · No warranty
    </p>
    <details class="mt-2">
      <summary class="cursor-pointer rounded-sm font-medium text-accent hover:underline focus-visible:outline-1 focus-visible:outline-accent">
        License and notices
      </summary>
      <div
        class="mt-2 max-h-72 overflow-auto rounded-sm border border-line bg-bg p-3 text-sm whitespace-pre-wrap select-text"
        tabindex="0"
        role="region"
        aria-label="Phyle license and notices"
      >
        {{ terms }}
      </div>
    </details>
    <h4 class="mt-5 mb-2 text-md font-semibold">
      {{ log.readingSince ? 'What’s new since ' + log.readingSince : 'Changelog' }}
    </h4>
    <details
      v-for="(release, index) in log.history"
      :key="release.version"
      :open="expanded(release.version, index)"
      class="border-t border-line"
    >
      <summary class="cursor-pointer rounded-sm py-3 font-medium hover:text-accent focus-visible:outline-1 focus-visible:outline-accent">
        <span class="mr-2 font-mono text-accent">{{ release.version }}</span>
        {{ release.title }}
        <time
          :datetime="release.date"
          class="float-right text-sm font-normal text-fg-muted"
        >
          {{ releaseDate(release.date) }}
        </time>
      </summary>
      <section
        v-for="group in release.groups"
        :key="group.label"
        class="pb-4"
      >
        <h5 class="text-sm font-semibold text-tag-purple">
          {{ group.label }}
        </h5>
        <ul class="space-y-3 pt-2">
          <li
            v-for="item in group.items"
            :key="item.title"
          >
            <strong class="font-semibold">{{ item.title }}</strong>
            <p class="mt-0.5">
              {{ item.description }}
              <a
                v-if="item.docs"
                :href="siteUrl(item.docs)"
                target="_blank"
                rel="noopener noreferrer"
                class="text-accent underline underline-offset-2 hover:text-fg"
                :aria-label="'Learn more about ' + item.title"
              >Learn more ↗</a>
            </p>
          </li>
        </ul>
      </section>
    </details>
    <p class="mt-4 text-sm text-fg-muted">
      Settings take effect as they’re changed, and are saved on their own.
    </p>
  </div>
</template>
