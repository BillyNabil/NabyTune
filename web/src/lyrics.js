import {vocab,cuts} from './reading-data.js';
// Matching the app's IPADIC segmentation while keeping the 20 MB dictionary out of
// the browser. Only a small vocabulary and word boundaries are included here.
function keyFor(text){
  let n=5381;
  for(const c of text)n=Math.imul(n,33)^c.codePointAt(0);
  return (n>>>0).toString(36);
}
export function roman(text){
  if(!/[ぁ-んァ-ン一-龥]/.test(text))return text;
  const split=cuts[keyFor(text)];if(!split)return '';
  let n=0,out='';
  for(const token of split.split('.')){
    const join=token.startsWith('-');
    const [chunk,idx='0']=token.replace('-','').split(':');
    const k=parseInt(chunk,36);
    const part=text.slice(n,n+k);n+=k;
    let reading=vocab[part]?.[Number(idx)]||part;
    if(part==='臓')reading='zou';
    if(part==='・')reading='/';
    if(part==='、')reading=',';
    if(part==='。')reading='.';
    if(part==='「'||part==='」')reading='"';
    if(!reading.trim())continue;
    if(join||!out||out.endsWith('/')||/^[.,!?/]/.test(reading))out+=reading;
    else out+=' '+reading;
  }
  return out.charAt(0).toUpperCase()+out.slice(1);
}
export function parseLrc(raw,song){
  const entries=[];
  for(const line of raw.split(/\r?\n/)){
    const m=line.match(/^\[(\d+):(\d+(?:\.\d+)?)\](.*)/);
    if(!m)continue;
    const at=Number(m[1])*60+Number(m[2])+song.offset;
    const text=m[3].trim();
    if(at>=song.duration||!text||!Number.isFinite(at))continue;
    entries.push({at,text});
  }
  entries.sort((a,b)=>a.at-b.at);
  if(entries.length<3)throw Error('No timed lines');
  return {lines:entries.map(({text})=>[text,roman(text)]),times:entries.map(e=>e.at),ends:entries.map((e,i)=>Math.min(entries[i+1]?.at||song.duration,e.at+Math.min(13.5,Math.max(4,e.text.length*.51))))};
}
const loaded=new Map();
export function lyricSheet(song){
  if(!loaded.has(song.id)){
    const work=(async()=>{
      const timeout=new AbortController(),timer=setTimeout(()=>timeout.abort(),9000);
      try{
        const request=await fetch('https://lrclib.net/api/get/'+song.lyricId,{signal:timeout.signal,credentials:'omit',referrerPolicy:'no-referrer'});
        if(!request.ok)throw Error('Timed lines unavailable');
        const result=await request.json();
        if(!result.syncedLyrics||Math.abs(result.duration-song.duration)>2.2)throw Error('Mismatched recording');
        return parseLrc(result.syncedLyrics,song);
      }finally{clearTimeout(timer)}
    })().catch(e=>{loaded.delete(song.id);throw e});
    loaded.set(song.id,work);
  }
  return loaded.get(song.id);
}
export function cue(song,seconds){
  let lo=0,hi=song.times.length;
  while(lo<hi){
    const i=(lo+hi)>>1;
    if(song.times[i]<=seconds+.002)lo=i+1;else hi=i;
  }
  return Math.max(0,lo-1);
}
