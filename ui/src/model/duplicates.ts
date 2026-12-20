import type { DuplicateCopy_Serialize as Copy } from '@/api/bindings';
import { included } from './cleanup';

export type Rule = 'oldest' | 'newest' | 'shortest';
export function suggestions(copies:Copy[], rule:Rule, preferred:string, separateDrives:boolean) {
  const score=(c:Copy) => rule==='shortest' ? c.item.name.length : rule==='newest' ? -c.modified : c.modified;
  const priority=(c:Copy) => c.library ? 0 : c.item.protected ? 1 : preferred && included(c.item.path,preferred) ? 2 : 3;
  const ordered = copies.slice().sort((a,b) => priority(a)-priority(b) || score(a)-score(b) || a.item.path.localeCompare(b.item.path));
  const keep = new Set<string>();
  const drives = new Set<string>();
  for (const copy of ordered) {
    if (!keep.size || copy.library || copy.item.protected || (separateDrives && !drives.has(copy.drive))) {
      keep.add(copy.item.path);
      drives.add(copy.drive);
    }
  }
  return { keep, ordered };
}

export function retention(copies:Copy[], chosen:Set<string>) {
  const retained=copies.filter(c=>!chosen.has(c.item.path));
  const proposed=copies.filter(c=>chosen.has(c.item.path) && !c.item.protected && !c.library);
  const pairs=[];
  for(const copy of proposed){
    const keeper=retained.find(k=>k.identity!==copy.identity && k.library) ?? retained.find(k=>k.identity!==copy.identity);
    if (!keeper) return null;
    pairs.push({candidate:copy.item, keeper:keeper.item});
  }
  return pairs;
}
