/** What a sidebar row is, for its menu: the sidebar's one context menu reads it from the row. */
export type SidebarItemKind = 'location' | 'device' | 'favorite' | 'group' | 'section' | 'background' | 'recent' | 'remote' | 'network';

/** What the sidebar's menu was opened on. */
export interface MenuTarget {
  readonly kind: SidebarItemKind;
  readonly id: string;
  readonly folder: string;
}
