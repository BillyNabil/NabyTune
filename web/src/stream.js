import {gsap} from 'gsap';
import {records,clamp} from './catalog.js';

const $=s=>document.querySelector(s);
const ease=(x)=>x*x*(3-2*x);
const blend=(a,b,u)=>a+(b-a)*u;
let pendingApi;
function youTubeApi(){
  if(window.YT?.Player)return Promise.resolve(window.YT);
  if(pendingApi)return pendingApi;
  pendingApi=new Promise((resolve,reject)=>{
    let script=document.createElement('script'),expired=false;
    const fail=()=>{
      if(expired)return;
      expired=true;clearTimeout(watch);pendingApi=null;script.remove();reject(new Error('The YouTube player could not load.'));
    };
    const watch=setTimeout(fail,11500);
    window.onYouTubeIframeAPIReady=()=>{
      if(expired)return;
      expired=true;clearTimeout(watch);resolve(window.YT);
    };
    script.src='https://www.youtube.com/iframe_api';script.async=true;
    script.onerror=fail;document.head.append(script);
  });
  return pendingApi;
}
// One visible, unmodified YouTube iframe moves between the two placeholder
// rectangles. Reparenting it would reset playback in most browsers.
export function stream({state:s,frames,onMeasure,notify},{status,progress,localStop,reflow}){
  const screen=$('.monitor'),videoHost=$('#tube'),problem=$('.no-feed'),head=$('.monitor-head');
  const homeSeat=$('#hero-seat'),playerSeat=$('#player-seat'),liveTitle=$('#live-title');
  let api,ready=false,desired=false,busy=false,token=0,requested='',timer;
  let anchor,seat,sw,sh,pos,lastPlace='',wasFloating=false,drag=null,detached=null;
  let measurePending=true,grabbed=false,lastTick=0,lastTime=0,preventRead=0,autoplayNote=false;
  let vol=.7,muted=false;
  const current=()=>records[s.index];
  function measure(){
    if(!s.live)return;
    const box=(node,off)=>{
      const r=node.getBoundingClientRect();
      return {x:r.left,y:r.top-off,w:r.width,h:r.height};
    };
    const viewport=$('.viewport').getBoundingClientRect();
    const offset=s.theater?0:viewport.top;
    anchor=box(homeSeat,viewport.top);
    anchor.x-=gsap.getProperty('.hero-flow','x')||0;
    anchor.y-=gsap.getProperty('.hero-flow','y')||0;
    seat=box(playerSeat,offset);
    sw=document.documentElement.clientWidth;sh=innerHeight;
    if(detached){
      detached.x=clamp(detached.x,5,sw-270);
      detached.y=clamp(detached.y,5,sh-249);
    }
    measurePending=false;lastPlace='';
  }
  function attachImmediately(){
    measurePending=true;
    if(!s.live)return;
    measure();position(true);
  }
  onMeasure.add(()=>{measurePending=true});
  const observe=new ResizeObserver(()=>{measurePending=true});
  observe.observe(homeSeat);observe.observe(playerSeat);
  window.visualViewport?.addEventListener('resize',()=>{measurePending=true},{passive:true});
  function position(snap=false,delta=16){
    if(!s.live||s.modal)return;
    if(measurePending)measure();
    if(!seat||!anchor||!sw)return;
    const p=s.theater?1:s.p;
    const viewportTop=s.theater?0:$('.viewport').getBoundingClientRect().top;
    const u=s.reduce?(p>.5?1:0):ease(clamp((p-.08)/.79));
    const inFlight=!s.theater&&p>0&&p<1;
    const outside=!s.theater&&p>.9&&viewportTop<Math.min(-44,innerHeight-$('.viewport').offsetHeight-89);
    if(outside!==wasFloating){
      screen.classList.toggle('free',outside);
      wasFloating=outside;
      if(!outside)detached=null;
    }
    let w=blend(anchor.w,seat.w,u),h=blend(anchor.h,seat.h,u);
    let x=blend(anchor.x,seat.x,u),y=viewportTop+blend(anchor.y,seat.y,u);
    if(outside){
      w=Math.min(sw<750?306:342,sw-24);h=298;
      x=detached?.x??(sw<720?(sw-w)/2:22);
      y=detached?.y??(sh-h-16);
    }
    w=Math.min(sw-12,Math.max(w,238));h=Math.max(outside?298:246,h);
    x=clamp(x,5,sw-w-5);y=clamp(y,6,Math.max(8,sh-h-6));
    const speed=s.reduce||snap||!pos||drag||inFlight?1:1-Math.exp(-delta*.013);
    const go=(from,to)=>Math.abs((from??to)-to)<.55?to:blend(from,to,speed);
    pos={x:go(pos?.x,x),y:go(pos?.y,y),w:go(pos?.w,w),h:go(pos?.h,h)};
    const next=[pos.x,pos.y,pos.w,pos.h].map(Math.round);
    if(next.join(',')===lastPlace)return;
    lastPlace=next.join(',');
    screen.style.transform='translate3d('+next[0]+'px,'+next[1]+'px,0)';
    screen.style.width=next[2]+'px';screen.style.height=next[3]+'px';
  }
  head.addEventListener('pointerdown',e=>{
    if(!wasFloating||e.target.closest('button,a')||!e.isPrimary||e.button!==0)return;
    const rect=screen.getBoundingClientRect();
    drag={dx:e.clientX-rect.left,dy:e.clientY-rect.top,id:e.pointerId};
    head.setPointerCapture(e.pointerId);
  });
  head.addEventListener('pointermove',e=>{
    if(!drag||drag.id!==e.pointerId)return;
    detached={x:e.clientX-drag.dx,y:e.clientY-drag.dy};position(true);
  });
  head.addEventListener('lostpointercapture',()=>drag=null);
  function setVolume(v,m){
    vol=v;muted=m;
    if(ready&&api){
      api.setVolume(Math.round(vol*100));if(muted||!vol)api.mute();else api.unMute();
    }
  }
  function hideError(){
    problem.hidden=true;videoHost.hidden=false;
  }
  function failure(){
    clearTimeout(timer);
    desired=busy=ready=false;
    status(false);screen.classList.remove('loading');
    if(api)try{api.destroy()}catch{}
    api=null;
    videoHost.replaceChildren();videoHost.hidden=true;problem.hidden=false;
    $('#external-song').href=current().link;
  }
  function begin(){
    if(s.live)return;
    s.live=true;
    screen.hidden=false;
    document.body.classList.add('listening');
    reflow();
    attachImmediately();
    if(!s.reduce)gsap.fromTo(screen,{opacity:.05},{opacity:1,duration:.41,overwrite:'auto'});
  }
  function updateRecord(){
    const data=current();
    liveTitle.textContent=data.name;
    liveTitle.title=data.name+' · '+data.artist;
    $('#external-song').href=data.link;
    document.querySelectorAll('.more-records [data-pick]').forEach(b=>b.hidden=Number(b.dataset.pick)===s.index);
  }
  function readClock(){
    if(!ready||!api||!s.live||!s.playing||performance.now()<preventRead||s.drag)return;
    const t=api.getCurrentTime();
    if(typeof t==='number'&&Number.isFinite(t)&&t>=0&&Math.abs(t-s.time)>.009)progress(t);
  }
  function playCurrent(){
    if(!ready||!api||s.modal||!desired)return;
    if(s.time>=current().duration-.16)s.time=0;
    setVolume(vol,muted);
    if(requested!==current().video){
      requested=current().video;
      api.loadVideoById({videoId:requested,startSeconds:s.time});
    }else{
      if(Math.abs(api.getCurrentTime()-s.time)>.48)api.seekTo(s.time,true);
      api.playVideo();
    }
    preventRead=performance.now()+290;
  }
  async function play(){
    if(s.modal)return;
    localStop();
    begin();updateRecord();hideError();desired=true;
    if(ready&&api){playCurrent();return}
    if(busy)return;
    busy=true;screen.classList.add('loading');
    let n=++token;
    if(location.protocol==='file:'){
      failure();problem.querySelector('span').textContent='Launch Open NabyTune.cmd to play music locally, or open this track on YouTube.';return;
    }
    try{
      let yt=await youTubeApi();
      if(n!==token||!s.live)return;
      videoHost.replaceChildren();
      const mount=document.createElement('div');
      videoHost.append(mount);
      const source=current();requested=source.video;
      timer=setTimeout(()=>{if(n===token&&!ready&&s.live)failure()},14500);
      api=new yt.Player(mount,{
        host:'https://www.youtube-nocookie.com',width:'100%',height:'100%',videoId:source.video,
        playerVars:{playsinline:1,controls:1,origin:location.origin,rel:0,start:Math.floor(s.time),autoplay:0},
        events:{
          onReady(e){
            if(n!==token)return;
            busy=false;ready=true;clearTimeout(timer);
            screen.classList.remove('loading');
            e.target.getIframe().title='Official YouTube music player';
            playCurrent();
          },
          onStateChange(e){
            if(n!==token||!ready)return;
            if(e.data===yt.PlayerState.PLAYING){
              if(s.modal){api.pauseVideo();return}
              if(!desired)desired=true;
              localStop();status(true);readClock();
            }
            if(e.data===yt.PlayerState.PAUSED){
              readClock();status(false);
            }
            if(e.data===yt.PlayerState.ENDED){
              desired=false;status(false);progress(0);
            }
          },
          onAutoplayBlocked(){
            if(n!==token)return;
            status(false);desired=false;
            notify('Press play inside YouTube to start this track.');
          },
          onError(){if(n===token)failure()}
        }
      });
    }catch{if(n===token)failure()}
  }
  function pause(){
    desired=false;readClock();
    if(ready&&api)api.pauseVideo();
    status(false);
  }
  function close(){
    pause();++token;clearTimeout(timer);
    if(api)try{api.destroy()}catch{}
    videoHost.replaceChildren();api=null;ready=busy=false;
    screen.classList.remove('loading','free');screen.hidden=true;
    wasFloating=false;s.live=false;pos=detached=drag=null;
    document.body.classList.remove('listening');
    reflow();
  }
  function seek(t){
    progress(t,true);preventRead=performance.now()+430;
    if(ready&&api&&requested===current().video)api.seekTo(t,true);
  }
  $('#reconnect').onclick=play;
  $('#close-air').onclick=close;
  $('#from-start').onclick=()=>{seek(0);play()};
  frames.add((now,delta)=>{
    if(!s.live||document.hidden)return;
    position(false,delta);
    if(now-lastTick>.038){lastTick=now;readClock()}
  });
  return {play,pause,close,seek,setVolume,updateRecord,toggle(){if(s.playing||busy&&desired)pause();else play()},reposition:attachImmediately};
}
