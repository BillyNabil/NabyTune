import assert from 'node:assert/strict';
import {readFile,stat,readdir} from 'node:fs/promises';
import {once} from 'node:events';
import {records,layouts,wrapList,appViews,clock,clamp} from './src/catalog.js';
import {parseLrc,cue,lyricSheet} from './src/lyrics.js';
import {createLocalServer} from './dev.mjs';

const text=path=>readFile(path,'utf8');
const html=await text('dist/index.html'),css=await text('dist/site.css');
async function asset(path){
  assert.ok(!path.includes('..')&&!path.startsWith('/'),'Unexpected path '+path);
  assert.ok((await stat('dist/'+path)).size>0,'Empty asset '+path);
}
function unique(values,label){assert.equal(new Set(values).size,values.length,'Duplicate '+label)}
const ids=Array.from(html.matchAll(/\sid="([^"]+)"/g),m=>m[1]);
unique(ids,'element ID');
assert.doesNotMatch(html,/\{\{\w+\}\}/);
for(const match of html.matchAll(/(?:href="#|aria-controls=")([^"]+)"/g))assert.ok(ids.includes(match[1]),'Missing target '+match[1]);
for(const match of html.matchAll(/\s(?:src|href|poster)="([^"]+)"/g)){
  const p=match[1];
  if(p.startsWith('#')||p.startsWith('https://'))continue;
  await asset(p);
}
for(const match of css.matchAll(/url\(["']?([^'")]+)["']?\)/g))if(!match[1].startsWith('data:'))await asset(match[1]);
assert.equal(layouts.length,8);
for(const [mode] of layouts)assert.ok(html.includes('data-layout="'+mode+'"'));
for(const [view] of appViews)await asset('assets/app/'+view+'.jpg');
assert.equal(wrapList.length,10);
assert.equal(Array.from(html.matchAll(/data-print="\d+"/g)).length,wrapList.length);
assert.equal(records.length,3);
unique(records.map(r=>r.video),'official video');
unique(records.map(r=>r.lyricId),'timed source');
assert.deepEqual(records.map(r=>r.id),['suzume','haru','kaiju']);
for(const r of records){
  assert.match(r.video,/^[a-zA-Z0-9_-]{11}$/);
  assert.equal(new URL(r.link).searchParams.get('v'),r.video);
  assert.equal(new URL(r.album).hostname,'music.apple.com');
  assert.ok(r.start>=0&&r.start<r.duration&&r.offset>=0);
  await asset(r.art);
  const art=await readFile('dist/'+r.art);
  assert.equal(art.toString('ascii',8,12),'WEBP');
}
assert.deepEqual((await readdir('dist/assets/audio')).sort(),['check.mp3']);
assert.deepEqual((await readdir('dist/assets/records')).sort(),records.map(r=>r.id+'.webp').sort());
for(const kind of ['wide','vertical']){
  await asset('assets/film/'+kind+'.webp');
  const movie=await readFile('dist/assets/film/'+kind+'.mp4');
  assert.equal(movie.toString('ascii',4,8),'ftyp');
  assert.ok(movie.indexOf('moov')<movie.indexOf('mdat'),'Expected a streamable MP4');
}
await asset('assets/film/poster.jpg');
assert.match(html,/data-credit/);
assert.match(html,/Official YouTube player/);
assert.doesNotMatch(html,/<iframe|<script\s+[^>]*src="https?:/i);
for(const src of [html,css,await text('dist/app.js'),await text('dist/instrument.js')]){
  assert.doesNotMatch(src,/C:[\\/]Users[\\/]|file:\/\/\/[A-Za-z]:|localhost:4176|127\.0\.0\.1:4176/i);
}
const meta=JSON.parse(html.match(/<script type="application\/ld\+json">([^<]+)<\/script>/)[1]);
assert.equal(meta.name,'NabyTune');
assert.equal(meta.downloadUrl,'https://github.com/BillyNabil/NabyTune/releases/tag/v'+meta.softwareVersion);
assert.ok(html.includes('href="'+meta.downloadUrl+'"'));
assert.ok(html.includes('class="version">v'+meta.softwareVersion+' '));
assert.ok(html.includes('download/v'+meta.softwareVersion+'/NabyTune-Setup.exe'));
assert.ok(html.includes('download/v'+meta.softwareVersion+'/NabyTune-portable.zip'));
assert.equal(clock(128.8),'2:08');assert.equal(clock(0),'0:00');
assert.equal(clamp(2),1);assert.equal(clamp(-.25),0);
const lrc=parseLrc('[ar:ignore]\n[00:04.05]four\n[00:00.1]one\n[00:03.00]\n[00:02]two\n[00:50]too late',{offset:1.25,duration:9});
assert.deepEqual(lrc.times,[1.35,3.25,5.3]);
assert.equal(cue(lrc,0),0);assert.equal(cue(lrc,3.2),0);assert.equal(cue(lrc,3.25),1);assert.equal(cue(lrc,50),2);
assert.equal(lrc.ends.at(-1),9);
assert.throws(()=>parseLrc('[00:00]only one',{duration:20,offset:0}));
console.log('Content OK – 3 releases, 8 layouts, 5 app views, 10 Wrapped previews, 2 films, lyric parser and seek');

const endpoint=process.argv.find(v=>v.startsWith('--url='))?.slice(6);
let local;
if(!endpoint){
  local=createLocalServer();
  local.listen(0,'127.0.0.1');
  await once(local,'listening');
}
const base=endpoint||'http://127.0.0.1:'+local.address().port+'/';
const request=(path,options={})=>fetch(new URL(path,base),{signal:AbortSignal.timeout(24000),...options});
try{
  const res=await request('index.html');
  assert.equal(res.status,200);assert.match(await res.text(),/NabyTune — Music player for Windows/);
  const contentTypes={'site.css':'text/css','app.js':'javascript','instrument.js':'javascript','assets/records/suzume.webp':'image/webp','assets/audio/check.mp3':'audio/mpeg'};
  for(const [path,type] of Object.entries(contentTypes)){
    const result=await request(path,{method:'HEAD'});
    assert.equal(result.status,200,path);assert.ok(result.headers.get('content-type').includes(type),path);
  }
  for(const key of ['wide','vertical']){
    const mp4='assets/film/'+key+'.mp4';
    const partial=await request(mp4,{headers:{Range:'bytes=0-31'}});
    assert.equal(partial.status,206);assert.equal((await partial.arrayBuffer()).byteLength,32);
    assert.match(partial.headers.get('content-range'),/^bytes 0-31\/\d+$/);
  }
  if(local){
    assert.equal((await request('assets/film/wide.mp4',{headers:{Range:'bytes=9999999999-'}})).status,416);
    assert.equal((await request('not-a-page')).status,404);
    assert.equal((await request('/',{method:'POST'})).status,405);
    assert.equal((await request('src/index.html')).status,404);
    assert.equal((await request('assets/audio/check.mp3',{headers:{Range:'bytes=-16'}}).then(r=>r.arrayBuffer())).byteLength,16);
  }
  console.log('HTTP OK – document, scripts, CSS, cover, EQ sample and both film byte ranges');
}finally{
  local?.closeAllConnections();local?.close();
}

if(process.argv.includes('--online')){
  for(const song of records){
    const oEmbed=await request('https://www.youtube.com/oembed?format=json&url='+encodeURIComponent(song.link));
    assert.equal(oEmbed.status,200,song.link);
    const {author_name}=await oEmbed.json();
    const timed=await lyricSheet(song);
    assert.ok(timed.times.length>20);
    assert.ok(timed.times.every((time,i)=>time>=0&&time<song.duration&&(!i||time>=timed.times[i-1])));
    const readings=timed.lines.filter(([line,roman])=>Boolean(roman)).length;
    assert.ok(readings>timed.lines.length*.8);
    console.log(song.name+' – '+author_name+' · '+timed.lines.length+' timed lines · '+readings+' with reading');
  }
  for(const name of ['NabyTune-Setup.exe','NabyTune-portable.zip']){
    const link='https://github.com/BillyNabil/NabyTune/releases/download/v'+meta.softwareVersion+'/'+name;
    const response=await request(link,{method:'HEAD'});
    assert.equal(response.status,200);assert.ok(Number(response.headers.get('content-length'))>1000000);
    console.log(name+' is reachable');
  }
}
