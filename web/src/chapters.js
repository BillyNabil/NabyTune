import {gsap} from 'gsap';
import {ScrollTrigger} from 'gsap/ScrollTrigger';
import {Flip} from 'gsap/Flip';
import {appViews,clamp,wrapList} from './catalog.js';
import {eqNames} from './music.js';
const $=q=>document.querySelector(q);
const all=q=>[...document.querySelectorAll(q)];
const selected=(buttons,btn)=>buttons.forEach(el=>el.setAttribute('aria-pressed',el===btn));
export function chapters({state:s,sound,previewImage,frames,onMeasure}){
  const options={
    mini:{description:'Keep playback in reach while you work. Drag the player to move it around this desktop.',styles:['Classic','Paper','Wide','Type','Frame']},
    float:{description:'Follow the current line over other windows. Pick a look and drag the lyrics into place.',styles:['Subtitle','Sleeve','Paper','Book']},
    eq:{description:'Hear all five bands on a test loop or open a song from your device. Your file stays in this browser.',styles:eqNames}
  };
  const space=$('.workspace'),desktop=$('.desktop'),studio=$('.studio-select'),strip=$('.style-strip'),explain=$('#explain');
  const features=all('[data-feature]'),layers=Object.keys(options).map(key=>$('#'+key));
  let feature='mini',look={mini:0,float:0,eq:0},tabs=[];
  const selectStyle=i=>tabs.forEach((btn,j)=>btn.setAttribute('aria-pressed',j===i));
  sound.onPreset(i=>{look.eq=i;if(feature==='eq')selectStyle(i)});
  function updateSkin(idx,animate=true){
    const layer=$('#'+feature);
    selectStyle(idx);
    if(feature==='eq'){sound.preset(idx);return}
    const name=options[feature].styles[idx];
    if(!name)return;
    look[feature]=idx;
    gsap.killTweensOf(layer);
    const pre=animate&&!s.reduce?Flip.getState(layer):null;
    layer.dataset.skin=name.toLowerCase();
    gsap.set(layer,{x:0,y:0,scale:1,rotate:0,opacity:1});
    if(pre)Flip.from(pre,{duration:.55,ease:'power4.out',scale:true});
  }
  function tab(id,animate=true){
    if(id!=='eq'&&sound.eq.active())sound.eq.stop();
    feature=id;
    const pane=$('#'+id);
    space.dataset.tab=id;
    layers.forEach(el=>{el.hidden=el!==pane;el.inert=el.hidden});
    features.forEach(btn=>btn.setAttribute('aria-pressed',btn.dataset.feature===id));
    explain.textContent=options[id].description;
    tabs=options[id].styles.map((label,i)=>{
      const btn=document.createElement('button');btn.type='button';btn.textContent=label;
      btn.onclick=()=>updateSkin(i);
      return btn;
    });
    strip.replaceChildren(...tabs);
    strip.setAttribute('aria-label',id==='eq'?'Equalizer preset':id==='float'?'Desktop lyric style':'Mini player style');
    selectStyle(look[id]);
    if(animate&&!s.reduce){
      gsap.killTweensOf(pane);
      gsap.fromTo(pane,{scale:.94,opacity:0},{scale:1,opacity:1,duration:.55,ease:'back.out(1.65)',overwrite:true});
      gsap.fromTo(explain,{opacity:.1,y:6},{opacity:1,y:0,duration:.33,overwrite:true});
      gsap.fromTo(tabs,{opacity:0,y:7},{opacity:1,y:0,duration:.42,stagger:.024,overwrite:true});
    }
  }
  features.forEach(btn=>btn.onclick=()=>{if(feature!==btn.dataset.feature)tab(btn.dataset.feature)});
  tab('mini',false);
  all('.moving').forEach(el=>{
    let drag=null;
    el.addEventListener('pointerdown',e=>{
      if(!e.isPrimary||e.button!==0||e.target.closest('input,button'))return;
      const rect=desktop.getBoundingClientRect();
      const dx=Math.max(0,(rect.width-el.offsetWidth)/2),dy=Math.max(0,(rect.height-el.offsetHeight)/2);
      gsap.killTweensOf(el);
      drag={x:e.clientX-gsap.getProperty(el,'x'),y:e.clientY-gsap.getProperty(el,'y'),dx,dy,id:e.pointerId};
      el.setPointerCapture(e.pointerId);
      if(!s.reduce)gsap.to(el,{scale:1.024,duration:.24});
    });
    el.addEventListener('pointermove',e=>{
      if(!drag||drag.id!==e.pointerId)return;
      const x=clamp(e.clientX-drag.x,-drag.dx,drag.dx),y=clamp(e.clientY-drag.y,-drag.dy,drag.dy);
      gsap.set(el,{x,y});
    });
    el.addEventListener('lostpointercapture',()=>{drag=null;gsap.to(el,{scale:1,duration:s.reduce?0:.43,ease:'back.out(2)'})});
  });
  new ResizeObserver(()=>gsap.set('.moving',{x:0,y:0})).observe(desktop);
  const viewButtons=all('[data-view]'),windowImage=$('.window img');
  function display(i){
    selected(viewButtons,viewButtons[i]);
    const [src,title,text]=appViews[i];
    windowImage.src='assets/app/'+src+'.jpg';windowImage.alt='NabyTune on Windows · '+title;
    $('#view-label').textContent=text;
    if(!s.reduce)gsap.fromTo(windowImage,{autoAlpha:.55,y:6},{autoAlpha:1,y:0,duration:.48,ease:'power3.out',overwrite:true});
  }
  viewButtons.forEach((btn,i)=>btn.onclick=()=>display(i));
  $('.window').onclick=()=>previewImage(windowImage.src,windowImage.alt);
  const carousel=$('.prints'),prints=all('.print'),printName=$('#print-name'),total=prints.length;
  let target=0,angle=0,index=0,drag=null,skip=false,width=0,distance=0,spread=0,visible=false,lastView=-100,requestDraw=true;
  const mod=(v,n=total)=>((v%n)+n)%n;
  function render(value){
    const rise=spread*42;
    const step=distance*(1-.27*spread);
    prints.forEach((item,i)=>{
      const delta=mod(i-value+total/2)-total/2,a=Math.abs(delta),x=delta*step;
      const z=-(a*width*.36);
      const rot=delta*(6.5+spread*2.2);
      const y=Math.pow(a,1.63)*width*.095+rise;
      const factor=clamp(1.02-a*.042,.7,1);
      item.style.transform='translate(-50%,-50%) translate3d('+x.toFixed(2)+'px,'+y.toFixed(2)+'px,'+z.toFixed(2)+'px) rotateZ('+rot.toFixed(3)+'deg) rotateY('+(-delta*4).toFixed(3)+'deg) scale('+factor.toFixed(3)+')';
      item.style.zIndex=String(20-Math.round(a*3));
      item.style.opacity=String(clamp(4.88-a));
      item.style.pointerEvents=a>4?'none':'auto';
    });
  }
  function measure(){
    width=prints[0].offsetWidth;
    distance=width*(innerWidth<700?.84:.935);
    requestDraw=true;
  }
  function choose(n){
    target=n;
    index=mod(n);
    printName.textContent=wrapList[index][0];
    prints.forEach((item,i)=>{
      item.setAttribute('aria-current',i===index?'true':'false');
      item.setAttribute('aria-label',(i===index?'Enlarge ':'Select ')+wrapList[i][0]+' design');
      item.tabIndex=i===index?0:-1;
    });
    requestDraw=true;
  }
  function enlarge(){
    const [name,caption]=wrapList[index];
    previewImage(prints[index].querySelector('img').src,name+' · '+caption);
  }
  function step(n){choose(target+n)}
  function jump(i){
    const diff=mod(i-index+total/2)-total/2;
    if(!diff)enlarge();else step(diff);
  }
  all('[data-move]').forEach(btn=>btn.onclick=()=>step(+btn.dataset.move));
  $('#view-print').onclick=enlarge;
  prints.forEach((b,i)=>b.addEventListener('click',e=>{if(!skip||e.detail===0)jump(i);skip=false}));
  $('.wrapped').addEventListener('keydown',e=>{
    if(!['ArrowRight','ArrowLeft'].includes(e.key))return;
    e.preventDefault();step(e.key==='ArrowRight'?1:-1);
    if(e.target.closest('.print'))prints[index].focus({preventScroll:true});
  });
  carousel.addEventListener('pointerdown',e=>{
    if(!e.isPrimary||e.button!==0)return;
    skip=false;
    drag={x:e.clientX,t:e.timeStamp,start:angle,id:e.pointerId,last:e.clientX,dt:0,speed:0};
  });
  carousel.addEventListener('pointermove',e=>{
    if(!drag||drag.id!==e.pointerId)return;
    const d=e.clientX-drag.x;
    if(Math.abs(d)<6&&!skip)return;
    if(!skip){skip=true;carousel.setPointerCapture(e.pointerId);carousel.classList.add('grabbing')}
    angle=drag.start-d/distance;
    const dt=Math.max(e.timeStamp-drag.t,1);
    drag.speed=(e.clientX-drag.last)/dt;drag.last=e.clientX;drag.t=e.timeStamp;
    requestDraw=true;
  });
  function release(e){
    if(!drag||e.pointerId!==drag.id)return;
    if(skip){
      const flick=(e.timeStamp-drag.t<82)?clamp(-drag.speed*.37,-1.5,1.5):0;
      choose(Math.round(angle+flick));
    }
    drag=null;carousel.classList.remove('grabbing');
    if(carousel.hasPointerCapture(e.pointerId))carousel.releasePointerCapture(e.pointerId);
  }
  ['pointercancel','pointerup','lostpointercapture'].forEach(type=>window.addEventListener(type,release));
  measure();choose(0);render(0);
  onMeasure.add(measure);
  new IntersectionObserver(([ent])=>{visible=ent.isIntersecting;requestDraw=true},{rootMargin:'270px'}).observe(carousel);
  ScrollTrigger.create({trigger:carousel,start:'top 110%',end:'center 68%',onUpdate:self=>{spread=s.reduce?0:1-self.progress;requestDraw=true}});
  frames.add((now,delta)=>{
    if(!visible)return;
    if(!drag){
      angle=s.reduce?target:angle+(target-angle)*(1-Math.exp(-.012*delta));
      if(Math.abs(angle-target)<.0005)angle=target;
    }
    if(Math.abs(lastView-angle)>.0003||requestDraw){render(angle);requestDraw=false;lastView=angle}
  });
  all('.faqs details').forEach(item=>{
    const summary=item.querySelector('summary');
    let expanded=false;
    summary.onclick=e=>{
      if(s.reduce)return;
      e.preventDefault();expanded=!expanded;
      const current=item.getBoundingClientRect().height;
      item.open=true;item.style.height='auto';
      const target=expanded?item.offsetHeight:summary.offsetHeight+1;
      gsap.fromTo(item,{height:current},{height:target,duration:.43,ease:'power3.out',overwrite:true,onComplete:()=>{
        item.open=expanded;item.style.height='';ScrollTrigger.refresh();
      }});
    };
    item.addEventListener('toggle',()=>{if(s.reduce){expanded=item.open;ScrollTrigger.refresh()}});
  });
}
