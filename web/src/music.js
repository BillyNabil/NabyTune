import {stream} from './stream.js';
import {lyricSheet,cue} from './lyrics.js';
import {equalizer} from './equalizer.js';
export {eqNames} from './equalizer.js';
import {gsap} from 'gsap';
import {records,clamp,clock} from './catalog.js';
import {icons} from './icons.js';
const $=(q,root=document)=>root.querySelector(q);
const all=(q,root=document)=>[...root.querySelectorAll(q)];
const root=document.documentElement;
const set=(nodes,value)=>nodes.forEach(el=>{if(el.textContent!==value)el.textContent=value});
const prop=(list,name,val)=>list.forEach(el=>el.setAttribute(name,val));
const formats=['both','original','latin'];
export function music(naby){
  const {state:s,frames,onMeasure,notify}=naby;
  const nowPlaying=all('[data-title]'),art=all('img[data-art]'),artist=all('[data-artist]');
  const playButtons=all('[data-play]'),seeks=all('.seek'),times=all('[data-elapsed]'),durations=all('[data-duration]');
  const track=$('.lyric-track'),currentText=all('[data-current]'),reading=all('[data-reading]');
  const wave=$('.wave-seek canvas'),ctx=wave.getContext('2d'),queue=$('#queue');
  const volume=$('#volume'),mute=$('#mute');
  const likes=new Set();
  let lines=[],positions=[],active=-1,language='both',lastClock='',lastValue=-1,lastWave=0,lastRatio=-1;
  let chosen=0,song=records[chosen],revision=0,dragging=null;
  let gain=parseFloat(volume.value),muted=false;
  const eq=equalizer({notify,state:s,frames,pauseStream:()=>radio.pause()});
  const radio=stream(naby,{status:applyPlay,localStop:eq.stop,progress(t,force=false){s.time=t;advance(t,force)},reflow(){
    centerLines();requestAnimationFrame(()=>{naby.onMeasure.forEach(fn=>fn())});
  }});
  function showVolume(){
    radio.setVolume(gain,muted);
    volume.style.setProperty('--progress',100*gain+'%');
    volume.setAttribute('aria-valuetext',Math.round(gain*100)+' percent');
    const silent=muted||gain===0;
    for(let btn of [mute,$('[data-tool=volume]')])btn.innerHTML=silent?icons.mute:icons.volume;
    mute.setAttribute('aria-label',silent?'Unmute':'Mute');
  }
  volume.oninput=()=>{gain=+volume.value;muted=false;showVolume()};
  mute.onclick=()=>{
    if(!gain){gain=.7;volume.value=gain;muted=false}else muted=!muted;
    showVolume();
  };
  showVolume();
  function applyPlay(on){
    if(s.playing===on)return;
    s.playing=on;
    if(on)s.hasPlayed=true;
    document.body.classList.toggle('playing',on);
    playButtons.forEach(btn=>{
      if(!btn.classList.contains('hit'))btn.innerHTML=on?icons.pause:icons.play;
      btn.setAttribute('aria-label',on?'Pause':'Play');
      if(btn.title)btn.title=on?'Pause':'Play';
    });
    $('#scratcher').setAttribute('aria-label',on?'Pause or drag the record to seek':'Play or drag the record to seek');
    $('#scratcher').title=(on?'Click to pause':'Click to play')+' or drag to seek';
  }
  const {play,pause,toggle}=radio;
  function seek(v){radio.seek(clamp(v,0,Math.max(song.duration-.05,0)))}
  function likeState(){
    const liked=likes.has(chosen);
    $('#like').setAttribute('aria-pressed',liked);
    $('#like').setAttribute('aria-label',liked?'Unlike this demo track':'Like this demo track');
    $('#like').title=liked?'Unlike this demo track':'Like this demo track';
  }
  $('#like').onclick=()=>{
    if(likes.has(chosen))likes.delete(chosen);else likes.add(chosen);
    likeState();
    if(!s.reduce)gsap.fromTo('#like svg',{scale:.45},{scale:1,duration:.56,ease:'elastic.out(1, .48)'});
  };
  async function fetchLines(target){
    const request=++revision;
    const retry=$('#retry-lyrics');retry.hidden=true;
    try{
      const result=await lyricSheet(target);
      if(request!==revision||target!==song)return;
      Object.assign(target,result);target.loaded=true;
      makeLyrics();advance(s.time,true);
    }catch{
      if(request!==revision||target!==song)return;
      retry.hidden=false;
      retry.onclick=()=>fetchLines(target);
    }
  }
  function select(idx,autoplay=true){
    idx=(idx+records.length)%records.length;
    if(s.live)pause();
    chosen=s.index=idx;song=records[chosen];s.duration=song.duration;
    s.time=song.start;
    root.dataset.record=song.id;
    root.style.setProperty('--art','url("'+song.art+'")');
    root.style.setProperty('--back',song.bg);root.style.setProperty('--accent',song.accent);
    $('[data-list]').setAttribute('aria-label',song.name+' by '+song.artist+'. Choose a demo track');
    set(nowPlaying,song.name);set(artist,song.artist);set(durations,clock(s.duration));
    art.forEach(img=>{img.src=song.art;if(img.alt)img.alt=song.name+' artwork'});
    all('[data-pick]').forEach(btn=>btn.setAttribute('aria-pressed',btn.dataset.pick==chosen));
    likeState();makeLyrics();lastValue=lastRatio=-1;advance(s.time,true);radio.updateRecord();
    if(!song.loaded)fetchLines(song);else $('#retry-lyrics').hidden=true;
    if(!s.reduce&&s.ready&&s.p>.82)gsap.fromTo('.cover img,.mini-art img',{scale:1.12,opacity:.18},{scale:1,opacity:1,duration:.54,overwrite:true,ease:'power3.out'});
    if(autoplay)play();
  }
  function change(by){select(chosen+by)}
  function makeLyrics(){
    active=-1;track.replaceChildren();lines=[];
    song.lines.forEach(([jp,latin],i)=>{
      const btn=document.createElement('button');btn.type='button';btn.className='verse';
      const top=document.createElement('span');top.className='line';
      top.textContent=language==='latin'&&latin?latin:jp;
      top.lang=language==='latin'&&latin?'ja-Latn':'ja';
      btn.append(top);
      if(language==='both'&&latin&&latin!==jp){
        const small=document.createElement('span');small.className='reading';small.lang='ja-Latn';small.textContent=latin;btn.append(small);
      }
      const t=song.times[i];
      btn.setAttribute('aria-label','Play from '+clock(t)+' · '+top.textContent);
      btn.addEventListener('click',()=>{seek(t+.02);if(!s.playing)play()});
      track.append(btn);lines.push(btn);
    });
    centerLines();
  }
  function centerLines(){
    positions=lines.map(el=>-(el.offsetTop+el.offsetHeight/2));
    const i=active<0?0:active;
    gsap.killTweensOf(track);gsap.set(track,{y:positions[i]||0});
  }
  function advance(t,force=false){
    const value=clamp(t/s.duration);
    const index=cue(song,t);
    const progress=(t-song.times[index])/Math.max(.15,song.ends[index]-song.times[index]);
    if(index!==active||force){
      const old=active;active=index;
      set(currentText,song.lines[index][0]);set(reading,song.lines[index][1]);
      lines.forEach((l,i)=>{
        l.classList.toggle('current',i===active);
        l.tabIndex=i===active?0:-1;
        if(i===active)l.setAttribute('aria-current','true');else l.removeAttribute('aria-current');
      });
      if(old!==active||force)gsap.to(track,{y:positions[active]||0,duration:old<0||s.reduce||s.drag||force&&Math.abs(old-active)>1?0:.52,ease:'power3.out',overwrite:true});
    }
    const lit=clamp(progress*1.06);
    if(Math.abs(lit-lastRatio)>.003||force){lines[active].style.setProperty('--lit',Math.round(lit*1000)/10+'%');lastRatio=lit}
    const elapsed=clock(t);
    if(lastClock!==elapsed){set(times,elapsed);lastClock=elapsed}
    const val=Math.round(value*1000);
    if(val!==lastValue||force){
      for(const input of seeks){
        if(document.activeElement!==input||Math.abs(Number(input.value)-val)>1)input.value=val;
        input.style.setProperty('--progress',value*100+'%');
        input.setAttribute('aria-valuetext',elapsed+' of '+clock(s.duration));
      }
      lastValue=val;
    }
  }

  function drawWave(now){
    if(!ctx||!s.inStory||s.p>.34||now-lastWave<1/30)return;
    lastWave=now;
    const n=39,f=wave.width/n,played=clamp(s.time/s.duration);
    ctx.clearRect(0,0,wave.width,wave.height);
    for(let j=0;j<n;j++){
      const a=.57+.41*Math.sin(j*.45+s.index*5)*Math.cos(j*.12+1.2);
      const b=a*(22+25*Math.cos(j*3.2+.21)**2);
      const energy=s.playing&&!s.reduce?(1+Math.sin(j*.56+s.time*6))*10:0;
      const h=6+b*.96+energy*.79;
      ctx.fillStyle=(played>=j/n)?'#174fe8':'#203857';
      ctx.globalAlpha=played>=j/n?.96:.66;
      ctx.beginPath();ctx.roundRect(j*f+1,(wave.height-h)/2,Math.max(f-3.7,2),h,5);ctx.fill();
    }
  }
  function onTick(t){
    s.level=s.playing&&!s.reduce?.5+.5*Math.sin(t*5.3):0;
    if(s.inStory&&s.p<.38)drawWave(t);
  }
  frames.add(onTick);
  onMeasure.add(centerLines);
  new ResizeObserver(centerLines).observe(track);
  playButtons.forEach(btn=>btn.addEventListener('click',toggle));
  all('[data-skip]').forEach(btn=>btn.addEventListener('click',()=>change(Number(btn.dataset.skip))));
  seeks.forEach(el=>{
    el.addEventListener('input',()=>seek(Number(el.value)/1000*s.duration));
    el.addEventListener('change',()=>advance(s.time,true));
  });
  const queueTrigger=$('[data-list]');
  function showQueue(show){
    queue.hidden=!show;document.body.classList.toggle('picking',show);queueTrigger.setAttribute('aria-expanded',show);
    if(show&&!s.reduce)gsap.fromTo(queue,{opacity:0,y:13,scale:.975},{opacity:1,y:0,scale:1,duration:.36,ease:'power3.out'});
  }
  records.forEach((r,i)=>{
    let button=document.createElement('button');button.type='button';button.dataset.pick=i;
    button.innerHTML='<img src="'+r.art+'" alt="" loading="lazy"><b>'+r.name+'<small>'+r.artist+'</small></b><span>'+clock(r.duration)+'</span>';
    queue.append(button);
    const other=button.cloneNode(true);
    $('.more-records').append(other);
    other.onclick=()=>select(i);
    button.onclick=()=>{showQueue(false);select(i);queueTrigger.focus({preventScroll:true})};
  });
  const credit=document.createElement('button');credit.type='button';credit.className='all-credits';credit.dataset.credit='';credit.textContent='Music credits';queue.append(credit);
  document.addEventListener('pointerdown',e=>{if(!e.target.closest('#queue,[data-list]'))showQueue(false)});
  queueTrigger.onclick=()=>showQueue(queue.hidden);
  const scratcher=$('#scratcher');
  const theta=(e,{x,y})=>Math.atan2(e.clientY-y,e.clientX-x);
  let suppressClick=false;
  scratcher.addEventListener('pointerdown',e=>{
    if(e.button!==0||!e.isPrimary)return;
    const r=scratcher.getBoundingClientRect();
    dragging={x:r.x+r.width/2,y:r.y+r.height/2,startX:e.clientX,startY:e.clientY,dist:0,seconds:s.time,spin:s.discAngle,was:s.playing,id:e.pointerId};
    dragging.a=theta(e,dragging);scratcher.setPointerCapture(e.pointerId);suppressClick=false;
  });
  scratcher.addEventListener('pointermove',e=>{
    const g=dragging;if(!g||e.pointerId!==g.id)return;
    if(!g.moved&&Math.hypot(e.clientX-g.startX,e.clientY-g.startY)<7)return;
    if(!g.moved){g.moved=true;suppressClick=true;pause()}
    const next=theta(e,g),d=next-g.a;
    g.dist+=Math.atan2(Math.sin(d),Math.cos(d));
    g.a=next;
    s.drag=g.spin-g.dist||.0001;
    const secs=g.seconds+g.dist/(2*Math.PI)*s.duration;
    s.time=(secs%s.duration+s.duration)%s.duration;
    advance(s.time);
  });
  function release(e){
    if(!dragging||e.pointerId!==dragging.id)return;
    const g=dragging;dragging=null;
    if(g.moved){seek(s.time);s.drag=0;if(g.was)play()}
    if(scratcher.hasPointerCapture(g.id))scratcher.releasePointerCapture(g.id);
  }
  ['pointerup','pointercancel','lostpointercapture'].forEach(ev=>scratcher.addEventListener(ev,release));
  scratcher.onclick=e=>{if(!suppressClick||!e.detail)toggle();suppressClick=false};
  const toolBtns=all('[data-tool]');
  function closeTools(){
    toolBtns.forEach(b=>{b.setAttribute('aria-expanded','false');document.getElementById(b.getAttribute('aria-controls')).hidden=true});
  }
  toolBtns.forEach(b=>b.onclick=()=>{
    const panel=document.getElementById(b.getAttribute('aria-controls')),open=panel.hidden;
    closeTools();
    if(open){
      panel.hidden=false;b.setAttribute('aria-expanded','true');
      if(!s.reduce)gsap.fromTo(panel,{opacity:0,x:7},{opacity:1,x:0,duration:.24,overwrite:true});
    }
  });
  document.addEventListener('pointerdown',e=>{if(!e.target.closest('.tool-panel,.tools'))closeTools()});
  document.addEventListener('keydown',e=>{
    if(e.key==='Escape'){
      if(!queue.hidden){showQueue(false);queueTrigger.focus({preventScroll:true})}
      const isOpen=toolBtns.find(b=>b.getAttribute('aria-expanded')==='true');
      if(isOpen){e.preventDefault();closeTools();isOpen.focus({preventScroll:true})}
    }
    if(e.altKey||e.ctrlKey||e.metaKey||s.modal)return;
    if(e.target.matches('.verse')&&['ArrowDown','ArrowUp'].includes(e.key)){
      e.preventDefault();const k=clamp(active+(e.key==='ArrowDown'?1:-1),0,lines.length-1);
      seek(song.times[k]+.01);lines[k].focus({preventScroll:true});return;
    }
    if(e.target.closest('input,textarea,button,a,summary,[contenteditable]'))return;
    if(e.code==='Space'&&(s.hasPlayed||s.inStory||s.inStudio)){e.preventDefault();if(!e.repeat){if(eq.active())eq.stop();else toggle()}}
  });
  const player=$('.player');
  for(const key of ['bg','lang','style']){
    const btns=all('[data-'+key+']');
    btns.forEach(btn=>btn.onclick=()=>{
      btns.forEach(b=>b.setAttribute('aria-pressed',b===btn));
      if(key==='bg')player.dataset.back=btn.dataset.bg;
      if(key==='style')$('.lyrics').dataset.style=btn.dataset.style;
      if(key==='lang'&&formats.includes(btn.dataset.lang)){language=btn.dataset.lang;makeLyrics();advance(s.time,true)}
      closeTools();centerLines();
    });
  }
  select(0,false);
  return {silent:()=>muted||!gain,play,pause,toggle,change,select,seek,advance,centerLines,closeTools,showQueue,radio,eq,preset:eq.preset,getPreset:eq.getPreset,onPreset:eq.onPreset};
}
