import {gsap} from 'gsap';
import {ScrollTrigger} from 'gsap/ScrollTrigger';
import {Flip} from 'gsap/Flip';
import Lenis from 'lenis';
import {clamp,records,appViews,wrapList} from './catalog.js';
import {icons} from './icons.js';
import {interlude} from './interlude.js';
import {music} from './music.js';
import {chapters} from './chapters.js';
gsap.registerPlugin(ScrollTrigger,Flip);
const $=(q,root=document)=>root.querySelector(q);
const all=(q,root=document)=>[...root.querySelectorAll(q)];
const body=document.body, html=document.documentElement;
const motion=matchMedia('(prefers-reduced-motion: reduce)');
const fine=matchMedia('(hover: hover) and (pointer:fine)');
const state={p:0,index:0,playing:false,hasPlayed:false,level:0,time:0,duration:records[0].duration,discAngle:0,drag:0,reduce:motion.matches,ready:false,inStory:true,beyond:false,inStudio:false,theater:false,modal:false};
const frames=new Set(), onMeasure=new Set();
let toastTimeout,scroller,heroAnim;
function notify(message){
  const note=$('#notices');
  note.textContent=message;
  clearTimeout(toastTimeout);
  toastTimeout=setTimeout(()=>{note.textContent=''},3700);
}
const naby=window.naby={state,frames,onMeasure,notify};
function setupLenis(){
  if(scroller)scroller.destroy();
  scroller=state.reduce?null:new Lenis({autoRaf:false,lerp:.102,wheelMultiplier:.93,smoothWheel:true,syncTouch:false,overscroll:true,stopInertiaOnNavigate:true});
  scroller?.on('scroll',ScrollTrigger.update);
}
setupLenis();
const sound=music(naby);
interlude(naby);
if('scrollRestoration' in history)history.scrollRestoration='manual';
const refresh=()=>{for (const fn of onMeasure)fn()};
function lock(open){
  body.classList.toggle('locked',open);
  if(open)scroller?.stop();else scroller?.start();
}
const pair=$('.stage-pair'),player=$('.player'),stage=$('.stage'),hardware=$('#hardware'),hero=$('.hero');
const layouts=$('.layout-picker'), sleeve=$('.cover'),hits=$('.hit-areas');
const cues=all('.island a');
let currentSection='',inApp=false,experience;
function highlight(id){
  if(id===currentSection)return;
  currentSection=id;
  cues.forEach(a=>{if(a.hash==='#'+id)a.setAttribute('aria-current','location');else a.removeAttribute('aria-current')});
}
function palette(){
  body.classList.toggle('head-dark',(state.p>.298&&!state.beyond)||inApp);
  body.classList.toggle('away',scrollY>80);
}
const smooth=(a,b,t)=>{let u=clamp((t-a)/(b-a));return u*u*(3-2*u)};
const values=(selector,prop,unit='')=>gsap.quickSetter(selector,prop,unit);
const copyY=values('.hero-flow','y','px'),copyX=values('.hero-flow','x','px'),copyFade=values('.hero-flow','opacity');
const bottomFade=values('.hero-baseline','opacity'),skyZoom=values('.sky','scale'),dusk=values('.dusk','opacity');
const stageFade=values(stage,'opacity'),headingY=values('.stage-heading','y','px'),playerY=values(player,'y','px');
const tabsY=values(layouts,'y','px'),tabsFade=values(layouts,'opacity'),artFade=values(sleeve,'opacity'),deckFade=values(hardware,'opacity');
const discRadius=values(sleeve,'borderRadius','%');
function morph(p,force=false){
  if(p===state.p&&!force)return;
  state.p=p;
  const reduced=state.reduce;
  const drift=reduced?0:1,hide=smooth(.015,.365,p),veil=smooth(.055,.483,p);
  const enter=smooth(.58,.899,p),appear=smooth(.815,.961,p);
  if(!p&&heroAnim?.isActive())return;
  if(p>.002&&heroAnim?.isActive())heroAnim.progress(1);
  copyX(-147*hide*drift);copyY(-40*hide*drift);copyFade(1-hide);
  bottomFade(1-smooth(0,.23,p));skyZoom(1+.32*drift*veil);dusk(veil);
  deckFade(reduced?1-smooth(.18,.38,p):1-smooth(.82,.956,p));
  stageFade(enter);headingY((1-enter)*53*drift);
  if(!state.theater){
    playerY((1-enter)*91*drift);tabsY((1-smooth(.62,.95,p))*32*drift);
    tabsFade(smooth(.63,.938,p));artFade(reduced?1:appear);
    if(!player.matches('[data-mode=vinyl]'))discRadius(5.2+44.8*(1-smooth(.842,1,p)));
  }
  if(hits.inert!==(p>.155))hits.inert=p>.155;
  if(hero.inert!==(p>.26)){
    hero.inert=p>.26;
    if(p>.26)sound.showQueue(false);
  }
  if(stage.inert!==(p<.829)){
    stage.inert=p<.829;
    if(p<.829)sound.closeTools();
  }
  hardware.style.visibility=p>=.985?'hidden':'visible';
  if(!state.inStudioArea)highlight(p>.55?'player':'');
  palette();
}
function measure(){
  if(state.theater||state.modal)return;
  const h=$('.viewport').offsetHeight,short=Math.max(0,h-document.documentElement.clientHeight);
  return short;
}
function setupStory(){
  morph(0,true);
  experience=ScrollTrigger.create({
    trigger:'#home',start:()=>'top top-='+(measure()||0),end:'bottom bottom',
    invalidateOnRefresh:true,
    onUpdate(self){morph(clamp(self.progress/.898))},
    onRefresh(self){morph(clamp(self.progress/.898),true);refresh()}
  });
  ScrollTrigger.create({trigger:'#home',start:'top top',end:'bottom 47%',onToggle:self=>{state.inStory=self.isActive||self.progress<.01}});
  function trackStage(){
    const beyond=scrollY>experience.end+innerHeight*.92;
    const studioView=scrollY>experience.end+innerHeight*.33;
    if(state.beyond!==beyond||state.inStudioArea!==studioView){
      state.beyond=beyond;state.inStudioArea=studioView;palette();
      if(!studioView&&state.p>.8)highlight('player');
    }
  }
  ScrollTrigger.create({start:0,end:'max',onUpdate:trackStage,onRefresh:trackStage});
  ScrollTrigger.create({trigger:'#studio',start:'top 75%',end:'bottom 30%',onToggle:self=>state.inStudio=self.isActive});
  ScrollTrigger.create({trigger:'#app',start:'top 7%',end:'bottom 7%',onToggle:self=>{inApp=self.isActive;palette()}});
  for(let [sel,key] of [['#studio','studio'],['#app','studio'],['#wrapped','wrapped'],['#about',''],['#download','download']]){
    ScrollTrigger.create({trigger:sel,start:'top 55%',end:'bottom 55%',onToggle:self=>{if(self.isActive)highlight(key)}});
  }
  ScrollTrigger.create({start:80,end:'max',onToggle:palette});
}
setupStory();
function go(id,instant=false,record=true){
  const target=document.getElementById(id);if(!target)return;
  setMenu(false);sound.showQueue(false);
  let pos=id==='home'?0:id==='player'?experience.start+(experience.end-experience.start)*.96:
    target.getBoundingClientRect().top+scrollY;
  pos=clamp(pos,0,document.documentElement.scrollHeight-innerHeight);
  if(record&&location.hash!=='#'+id){
    try{history.pushState(null,'','#'+id)}catch{}
  }
  if(scroller){
    const distance=Math.abs(pos-scrollY);
    scroller.scrollTo(pos,{immediate:instant,duration:clamp(.86+distance*.0002,.78,1.84),easing:t=>1-Math.pow(1-t,4),force:true});
  }else window.scrollTo({top:pos,behavior:'instant'});
}
const menu=$('#mobile-menu'),menuBtn=$('.menu-toggle');
let playAfterMenu=false;
function setMenu(open){
  if(open===!menu.hidden)return;
  menuBtn.setAttribute('aria-expanded',open);menuBtn.setAttribute('aria-label',open?'Close menu':'Open menu');menuBtn.innerHTML=open?icons.close:icons.menu;
  menu.hidden=!open;
  body.classList.toggle('menu-open',open);
  if(open){
    sound.showQueue(false);
    playAfterMenu=state.playing;
    if(playAfterMenu)sound.pause();
  }else if(playAfterMenu){
    playAfterMenu=false;
    if(state.live&&!state.modal)sound.play();
  }
  if(open&&!state.reduce){
    gsap.fromTo(menu,{opacity:0,y:-9,scale:.985},{opacity:1,y:0,scale:1,duration:.38,ease:'power3.out',overwrite:true});
    gsap.fromTo(all('a',menu),{opacity:0,y:-7},{opacity:1,y:0,duration:.28,stagger:.035,overwrite:true});
  }
}
menuBtn.onclick=()=>setMenu(menu.hidden);
document.addEventListener('pointerdown',e=>{if(!e.target.closest('.site-head'))setMenu(false)});
document.addEventListener('keydown',e=>{if(e.key==='Escape'&&!menu.hidden){setMenu(false);menuBtn.focus()}});
all('a[href^="#"]').forEach(a=>a.addEventListener('click',e=>{
  e.preventDefault();const id=a.hash.slice(1);go(id);
  if(!e.detail){
    const target=document.getElementById(id);
    if(!target.hasAttribute('tabindex'))target.tabIndex=-1;
    target.focus({preventScroll:true});
  }
}));
$('#dock-to-player').onclick=()=>go('player');
window.addEventListener('popstate',()=>go(location.hash.slice(1)||'home',true,false));
function layout(id){
  const option=layouts.querySelector('[data-layout="'+id+'"]');
  if(option&&layouts.scrollWidth>layouts.clientWidth)layouts.scrollTo({
    left:option.getBoundingClientRect().left-layouts.getBoundingClientRect().left+layouts.scrollLeft-(layouts.clientWidth-option.clientWidth)/2,
    behavior:state.reduce?'instant':'smooth'
  });
  if(id===player.dataset.mode)return;
  const before=Flip.getState('.player .sleeve-inner,.player-controls,.lyrics',{props:'opacity'});
  player.dataset.mode=id;
  all('[data-layout]').forEach(btn=>btn.setAttribute('aria-pressed',btn.dataset.layout===id));
  gsap.set(sleeve,{borderRadius:id==='vinyl'?'50%':'5.2%',opacity:1});
  sound.closeTools();sound.centerLines();
  if(!state.reduce){
    Flip.from(before,{duration:.58,ease:'power3.inOut',scale:true,absolute:false,prune:true,onComplete:()=>{sound.centerLines();refresh()}});
    gsap.fromTo('.player-art',{opacity:.55},{opacity:1,duration:.54,clearProps:'opacity',overwrite:true});
  }
  refresh();
}
all('[data-layout]').forEach(b=>b.addEventListener('click',()=>layout(b.dataset.layout)));
const theater=$('#theater'),pop=$('#pop-player');
function setTheater(expand){
  sound.closeTools();
  if(expand){
    state.theater=true;
    theater.append(pair,layouts);
    theater.show();body.classList.add('theater-open');
    $('main').inert=true;$('.site-head').inert=true;lock(true);
  }else{
    state.theater=false;
    stage.append(pair,layouts);
    $('main').inert=false;$('.site-head').inert=false;
    body.classList.remove('theater-open');
    if(theater.open)theater.close();
    lock(false);
  }
  pop.innerHTML=expand?icons.close:icons.expand;
  pop.setAttribute('aria-label',expand?'Close expanded player':'Expand player');pop.title=pop.getAttribute('aria-label');
  pop.focus({preventScroll:true});
  refresh();
  requestAnimationFrame(()=>{
    refresh();
    if(!expand&&!state.theater){
      // Rotating a phone changes the sticky scroll range behind the dialog.
      // Return to the player's seat instead of the old absolute pixel offset.
      scroller?.resize();
      ScrollTrigger.refresh();
      go('player',true,false);
      sound.radio.reposition();
    }
  });
}
pop.onclick=()=>setTheater(!state.theater);
theater.addEventListener('cancel',e=>{e.preventDefault();setTheater(false)});
document.addEventListener('keydown',e=>{
  if(e.key==='Escape'&&state.theater&&!state.modal&&!e.defaultPrevented)setTheater(false);
});

const viewer=$('#viewer'),media=$('.media',viewer),caption=$('.caption',viewer);
let resumeTrack=false,resumeCheck=false;
function openViewer(item,title,video=false){
  if(viewer.open)return;
  state.modal=true;setMenu(false);
  resumeTrack=state.playing;resumeCheck=sound.eq.active();
  if(resumeTrack)sound.pause();if(resumeCheck)sound.eq.stop();
  viewer.classList.toggle('is-credit',item.classList.contains('sources'));
  lock(true);media.replaceChildren(item);caption.textContent=title;
  viewer.setAttribute('aria-label',title);
  viewer.showModal();$('.viewer-inner',viewer).scrollTop=0;
  if(!state.reduce)gsap.fromTo('.viewer-inner',{opacity:.2,scale:.96,y:28},{opacity:1,scale:1,y:0,duration:.54,ease:'power4.out',clearProps:'transform,opacity'});
  if(video)item.play().catch(()=>{});
}
function previewImage(src,title){
  const img=new Image();img.src=src;img.alt=title;
  openViewer(img,title);
}
$('.close-view').onclick=()=>viewer.close();
viewer.addEventListener('click',e=>{if(e.target===viewer||e.target.matches('.viewer-inner'))viewer.close()});
viewer.addEventListener('close',()=>{
  let video=$('video',viewer);
  if(video){video.pause();video.removeAttribute('src');video.load()}
  media.replaceChildren();state.modal=false;lock(state.theater);if(resumeTrack)sound.play();if(resumeCheck)sound.eq.play();
});
all('[data-film]').forEach(el=>el.onclick=()=>{
  const v=document.createElement('video');
  const kind=matchMedia('(orientation:portrait)').matches?'vertical':'wide';
  v.poster='assets/film/'+kind+'.webp';v.src='assets/film/'+kind+'.mp4';v.controls=true;v.playsInline=true;
  v.volume=Math.min(Number($('#volume').value),.8);
  v.muted=sound.silent();
  v.addEventListener('error',()=>{if(v.getAttribute('src'))caption.textContent='This browser could not play the film. Try a browser with MP4 support.'});
  openViewer(v,'NabyTune · Product film',true);
});
function showCredits(){
  sound.showQueue(false);
  const credits=$('#sources').content.firstElementChild.cloneNode(true);
  const list=$('.releases',credits);
  records.forEach(r=>{
    const row=document.createElement('article');
    row.innerHTML='<img alt="" src="'+r.art+'"><div><b>'+r.name+' <span lang="ja">'+r.jp+'</span></b><p>'+r.artist+'<br>'+r.label+'</p><div><a target="_blank" rel="noopener" href="'+r.link+'">YouTube</a><a target="_blank" rel="noopener" href="'+r.album+'">Release artwork</a></div></div>';
    list.append(row);
  });
  openViewer(credits,'Music credits');
}
all('[data-credit]').forEach(btn=>btn.addEventListener('click',showCredits));
chapters({...naby,sound,previewImage});
function attachMotion(){
  const mediaQueries=gsap.matchMedia();
  mediaQueries.add('(prefers-reduced-motion: no-preference)',()=>{
    if(scrollY<1){
      heroAnim=gsap.timeline({defaults:{ease:'power4.out'}})
        .from('.title-row>span',{yPercent:90,rotate:2.7,transformOrigin:'left bottom',stagger:.085,duration:.96,clearProps:'transform'},0)
        .from('.hero-copy p,.hero-actions',{y:22,opacity:0,stagger:.087,duration:.71,clearProps:'opacity,transform'},.24)
        .from('.site-head .head-inner',{y:-12,opacity:0,duration:.77,clearProps:'opacity,transform'},.07)
        .from('.hero-baseline>*:not(.queue)',{y:16,opacity:0,duration:.74,clearProps:'opacity,transform'},.38);
    }
    all('[data-reveal]').forEach(el=>{
      gsap.from(el,{yPercent:26,opacity:0,duration:1.05,ease:'power4.out',scrollTrigger:{trigger:el,start:'top 95%',once:true},clearProps:'transform,opacity'});
    });
    gsap.from('.workspace',{opacity:.07,y:50,scale:.94,rotate:3,duration:1.24,ease:'power4.out',scrollTrigger:{trigger:'.workspace',start:'top 94%',once:true},clearProps:'transform,opacity'});
    gsap.fromTo('.space-art',{scale:1.14,yPercent:-4},{scale:1.12,yPercent:4,ease:'none',scrollTrigger:{trigger:'.workspace',start:'top bottom',end:'bottom top',scrub:.55}});
    gsap.fromTo('.window',{rotateX:12,scale:.84,transformOrigin:'center bottom'},{rotateX:0,scale:1,scrollTrigger:{trigger:'.window-wrap',start:'top 104%',end:'center 55%',scrub:.45},ease:'power2.out'});
    gsap.from('.record-trio span',{xPercent:i=>(1-i)*45,y:103,rotation:0,scale:.82,opacity:.35,duration:1,stagger:.08,ease:'back.out(1.38)',scrollTrigger:{trigger:'.record-trio',start:'top 94%',once:true}});
    gsap.fromTo('.landing-sky',{yPercent:5},{yPercent:0,ease:'none',scrollTrigger:{trigger:'#download',start:'top bottom',end:'bottom bottom',scrub:true}});
    gsap.from('.faqs details',{y:22,opacity:0,duration:.87,stagger:.06,clearProps:'opacity,transform',ease:'power3.out',scrollTrigger:{trigger:'.faqs',start:'top 91%',once:true}});
  });
  all('.magnet').forEach(el=>{
    const x=gsap.quickTo(el,'x',{duration:.42,ease:'power3.out'}),y=gsap.quickTo(el,'y',{duration:.42,ease:'power3.out'});
    el.addEventListener('pointermove',e=>{
      if(state.reduce||!fine.matches)return;
      const box=el.getBoundingClientRect();
      x((e.clientX-box.x-box.width/2)*.086);y((e.clientY-box.y-box.height/2)*.144);
    });
    el.addEventListener('pointerleave',()=>{x(0);y(0)});
  });
}
attachMotion();
motion.addEventListener('change',()=>{
  state.reduce=motion.matches;setupLenis();ScrollTrigger.refresh();morph(state.p,true);
});
gsap.ticker.lagSmoothing(500,32);
gsap.ticker.add((seconds,delta)=>{
  scroller?.raf(seconds*1000);
  for(const tick of frames)tick(seconds,delta);
});
ScrollTrigger.addEventListener('refresh',refresh);
window.addEventListener('resize',()=>{if(getComputedStyle(menuBtn).display==='none')setMenu(false);refresh()},{passive:true});
document.fonts.ready.then(()=>{refresh();ScrollTrigger.refresh()});
window.addEventListener('load',()=>{
  scroller?.resize();ScrollTrigger.refresh();
  if(location.hash){
    const entry=location.hash.slice(1);
    go(entry,true,false);
    requestAnimationFrame(()=>{if(location.hash==='#'+entry)go(entry,true,false)});
  }
});
state.ready=true;
