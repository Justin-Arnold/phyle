<script setup vapor lang="ts">
import { computed } from 'vue';
import { useSession } from '@/stores/session';
import LucideIcon from '../LucideIcon.vue';
import { ICONS, type IconName } from '@/model/icons';
import IconButton from '../IconButton.vue';
import SidebarNameEditor from './SidebarNameEditor.vue';

const props = defineProps<{
  title: string;
  sectionId: string;
  groupId?: string;
  editing?: boolean;
  temporary?: boolean;
  /** A small icon button beside the title, such as + or ×, shown while the section is pointed at or focused. */
  actionIcon?: IconName;
  /** What the action does, for its tooltip and its name. */
  actionLabel?: string;
}>();
const emit = defineEmits<{ action: []; finish: [] }>();
const session = useSession();
const expanded = computed(() => props.temporary || !session.collapsedSections.includes(props.sectionId));
</script>

<template>
  <section
    class="group/section flex flex-col gap-px"
    :aria-label="title"
    :data-section="sectionId"
  >
    <header
      class="flex h-7 items-center text-xs font-medium text-fg-faint"
      :data-sidebar-item="groupId ? 'group' : 'section'"
      :data-item-id="groupId ?? sectionId"
    >
      <h2 class="min-w-0 flex-1">
        <SidebarNameEditor
          v-if="editing && groupId"
          kind="group"
          :item-id="groupId"
          :name="title"
          @finish="emit('finish')"
        />
        <button
          v-else
          type="button"
          class="flex h-7 w-full items-center gap-1 rounded-sm px-1 text-left hover:bg-elevated hover:text-fg focus-visible:outline-1 focus-visible:outline-accent"
          :aria-expanded="expanded"
          @click="session.setCollapsed([sectionId], expanded)"
        >
          <LucideIcon
            :icon="ICONS['chevron-right']"
            :class="expanded ? 'rotate-90' : ''"
          />
          <span class="truncate">{{ title }}</span>
        </button>
      </h2>
      <span
        v-if="actionIcon && actionLabel"
        class="opacity-0 group-focus-within/section:opacity-100 group-hover/section:opacity-100"
      >
        <IconButton
          :icon="ICONS[actionIcon]"
          :label="actionLabel"
          small
          @press="emit('action')"
        />
      </span>
    </header>
    <slot v-if="expanded" />
  </section>
</template>
