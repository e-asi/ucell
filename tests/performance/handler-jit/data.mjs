/** CSV files contain only controlled labels and numeric fields. Historical samples may be gzipped. */
import fs from 'node:fs';
import path from 'node:path';
import {gunzipSync} from 'node:zlib';

export const history = new URL('./history/2026-11-26/',import.meta.url);
export function median(values) {
  if (!values.length) throw Error('Empty median');
  const a = [...values].sort((a,b)=>a-b);
  return (a[Math.floor((a.length-1)/2)]+a[Math.floor(a.length/2)])/2;
}
export function p99(values) {
  return [...values].sort((a,b)=>a-b)[Math.ceil(.99*values.length)-1];
}
export function appendCSV(dir,name,rows) {
  if (!rows.length) return;
  const file=path.join(dir,name+'.csv');
  let header=fs.existsSync(file)?'':Object.keys(rows[0]).join(',')+'\n';
  fs.appendFileSync(file,header+rows.map(r=>Object.values(r).join(',')).join('\n')+'\n');
}
export function readCSV(dir,name) {
  const file=path.join(dir,name+'.csv');
  const s=fs.existsSync(file)?fs.readFileSync(file,'utf8'):gunzipSync(fs.readFileSync(file+'.gz')).toString('utf8');
  const [header,...lines]=s.trimEnd().split(/\r?\n/);
  const keys=header.split(',').map(k=>k==='ucell_mailbox_or_reference_dispatch_ns'?'cel_mailbox_or_reference_dispatch_ns':k);
  return lines.map(line=>{
    const cells=line.split(',');
    if (cells.length!==keys.length) throw Error('Bad CSV row in '+name);
    return Object.fromEntries(keys.map((k,i)=>[k,cells[i]!==''&&Number.isFinite(Number(cells[i]))?Number(cells[i]):cells[i]]));
  });
}
