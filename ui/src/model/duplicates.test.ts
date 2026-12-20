import { it, expect } from 'vitest';
import type { DuplicateCopy_Serialize as Copy } from '@/api/bindings';
import { retention, suggestions } from './duplicates';

function copy(path:string,drive:string,modified:number,library=false):Copy {
  return {item:{path,name:path.split('/').at(-1),protected:library},drive,modified,identity:path,library} as Copy;
}
const a=copy('/old/a','1',1), b=copy('/new/b','1',2), c=copy('/library/c','2',3,true);

it('prefers the library and optionally retains one copy per drive',()=>{
  expect([...suggestions([a,b,c],'oldest','',false).keep]).toEqual(['/library/c']);
  expect([...suggestions([a,b,c],'newest','',true).keep]).toEqual(['/library/c','/new/b']);
  expect([...suggestions([a,b],'oldest','/new',false).keep]).toEqual(['/new/b']);
});

it('a selected group needs an independent remaining copy',()=>{
  expect(retention([a,b],new Set(['/old/a','/new/b']))).toBeNull();
  expect(retention([a,{...b,identity:a.identity}],new Set(['/old/a']))).toBeNull();
  expect(retention([a,b,c],new Set(['/old/a']))?.[0]?.keeper.path).toBe('/library/c');
});
