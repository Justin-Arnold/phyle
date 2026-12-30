/** A checked folder covers its checked descendants. An unchecked child
 * blocks the folder, even for an action started outside the collection. */
export function cleanupSelection<T extends {path: string}>(selected: T[], excluded: string[]) {
  const paths = new Set(selected.map(r => r.path));
  const covered = (path: string) => {
    let i = path.lastIndexOf('/');
    while (i > 0) {
      if (paths.has(path.slice(0, i))) return true;
      i = path.lastIndexOf('/', i - 1);
    }
    return false;
  };
  const conflict = excluded.find(path => paths.has(path) || covered(path));
  const roots = selected.filter(item => !covered(item.path));
  return { roots, conflict };
}

export const included = (path: string, parent: string) => path === parent || path.startsWith(parent === '/' ? '/' : parent + '/');
