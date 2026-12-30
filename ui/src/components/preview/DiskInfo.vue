<script setup vapor lang="ts">
import { computed } from 'vue';
import { Folder, File, HardDrive, ListChecks } from 'lucide';
import { formatSize } from '@/model/format';
import { useCollection } from '@/stores/collection';
import { useDisk } from '@/stores/disk';
import LucideIcon from '../LucideIcon.vue';

const disk = useDisk();
const list = useCollection();
const row = computed(() => disk.tool === 'Disk Explorer' ? disk.selected ?? disk.folder : null);
</script>

<template>
  <section class="flex min-h-0 flex-col gap-3 overflow-y-auto p-4 text-sm">
    <template v-if="list.open">
      <LucideIcon
        :icon="ListChecks"
        size="lg"
        class="text-accent"
      />
      <strong>Cleanup list</strong>
      <span>{{ list.selection.roots.length }} selected · {{ formatSize(list.bytes) }} on disk</span>
    </template>
    <template v-else-if="row">
      <LucideIcon
        :icon="row.folder ? Folder : File"
        size="lg"
        class="text-accent"
      />
      <strong class="text-base wrap-anywhere">{{ row.name }}</strong>
      <p class="wrap-anywhere text-fg-muted">
        {{ row.path }}
      </p>
      <dl class="grid grid-cols-2 gap-2 border-t border-line pt-3">
        <dt>On disk</dt><dd class="text-right">
          {{ formatSize(row.disk) }}
        </dd>
        <dt>File size</dt><dd class="text-right">
          {{ formatSize(row.logical) }}
        </dd>
        <template v-if="row.folder">
          <dt>Files</dt><dd class="text-right">
            {{ row.files.toLocaleString() }}
          </dd>
        </template>
      </dl>
      <span
        v-if="row.skipped"
        class="text-warning"
      >Some entries could not be read.</span>
    </template>
    <template v-else>
      <LucideIcon
        :icon="HardDrive"
        size="lg"
        class="text-accent"
      />
      <strong>{{ disk.tool }}</strong>
      <span v-if="disk.scanning">Scanning · {{ disk.count.toLocaleString() }} entries</span>
      <template v-if="disk.tool==='Duplicate Finder'">
        <span
          v-for="path in disk.comparisonRoots"
          :key="path"
          class="wrap-anywhere"
        >{{ path }}</span>
      </template>
      <span
        v-else-if="disk.root"
        class="wrap-anywhere text-fg-muted"
      >Scan location · {{ disk.root }}</span>
      <span>{{ list.items.length }} collected for review</span>
    </template>
  </section>
</template>
