import * as T from 'three';
import {buildInstrument} from './hifi.js';
import {display,face,core,keycap} from './finishes.js';
import {records,clamp,clock} from './catalog.js';
const $=s=>document.querySelector(s);
const tau=Math.PI*2, lerp=(a,b,u)=>a+(b-a)*u;
const smooth=(a,b,t)=>{const r=clamp((t-a)/(b-a));return r*r*(3-2*r)};
const vec=(...v)=>new T.Vector3(...v);
const touch=matchMedia('(pointer:coarse)');
const mask=$('#hardware'),canvas=$('#device'),mirror=$('.replica'),plate=$('.replica-case'),circle=$('.replica-disc'),hits=[...mask.querySelectorAll('.hit')];
const origin=$('#origin'), destination=$('#dock');
const depth=2100;
const player=window.naby;
const N=()=>player.state;
const pointer={x:0,y:0,tx:0,ty:0};
const hover=[0,0,0],pressed=[0,0,0],lights=[0,0,0];
const images=new Map();
const camera=new T.PerspectiveCamera(30,1,128,4600);
camera.position.z=depth;
const scene=new T.Scene();
let renderer,device,panel,sz,scale,ox,oy,dx,dy,dSize,spin=0,speed=0,enter=0,record=-1,artTime=0,loadingId='',lastTime=0,lastProgress=-1,frames=0;
let entering=false,cheap=false,composite=false,dirty=true,measureNext=true;
let lcd=display(),period=0,start=0;
let activeArt=null;
let performanceMode='high',dpr=1,slow=0;
const shell=new T.Object3D(),label=new T.Object3D();
const high=matchMedia('(min-width: 1150px)');
const localPosition=vec(0,44*.9856,2.8);
const faceMatrix=new T.Matrix4().makeScale(1,-1,1),cssMat=new T.Matrix4();
const transform=obj=>{
  obj.updateMatrix();
  const elements=cssMat.copy(faceMatrix).multiply(obj.matrix).multiply(faceMatrix).elements;
  return 'translate(-50%,-50%) scale3d('+scale+','+scale+','+scale+') matrix3d('+elements.map(n=>Math.abs(n)<.0000001?0:n).join(',')+')';
};
function loadCover(idx){
  if(images.has(idx))return images.get(idx);
  const source=records[idx].art;
  const promise=new Promise((ok,fail)=>{
    const image=new Image();
    image.onload=()=>{ const tex=new T.Texture(image);tex.colorSpace=T.SRGBColorSpace;tex.anisotropy=4;tex.needsUpdate=true;ok(tex); };
    image.onerror=fail;image.src=source;
  });
  images.set(idx,promise);
  return promise;
}
function changeCover(index,force=false){
  const r=records[index];
  record=index;
  loadingId=r.id;
  circle.style.backgroundImage='url("'+r.art+'")';
  if(!device)return;
  loadCover(index).then(tex=>{
    if(loadingId!==r.id||!device)return;
    const u=device.skin.uniforms;
    u.last.value=u.cover.value||tex;u.cover.value=tex;
    artTime=(force||N().reduce||!activeArt)?1:0;
    u.mixAmount.value=artTime;
    activeArt=tex;dirty=true;
  }).catch(()=>fallback());
}
function fallback(){
  renderer?.dispose();renderer=null;device=null;
  mask.classList.remove('ready-gl');
  if(!panel)panel=face(2);
  if(!composite){
    composite=true;
    plate.style.backgroundImage='url("'+panel.toDataURL()+'")';
    const coreArt=core().toDataURL();
    circle.style.setProperty('--hub','url("'+coreArt+'")');
    for(let type of ['prev','play','next']){
      const cap=document.createElement('i');cap.className='cap '+type;
      cap.style.backgroundImage='url("'+keycap(type).toDataURL()+'")';
      if(type==='play'){
        cap.dataset.pause=keycap('pause').toDataURL();
        cap.dataset.play=keycap('play').toDataURL();
      }
      plate.appendChild(cap);
    }
    plate.appendChild(lcd.canvas);
  }
  mask.classList.add('ready-css');
  measureNext=dirty=true;
}
function measure(){
  const box=mask.getBoundingClientRect(),home=origin.getBoundingClientRect(),target=destination.getBoundingClientRect();
  sz={w:Math.round(box.width),h:Math.round(box.height)};
  scale=home.width/490;
  ox=home.left+home.width/2-box.left;oy=home.top+home.height/2-box.top;
  dx=target.left+target.width/2-box.left;dy=target.top+target.height/2-box.top-(new DOMMatrixReadOnly(getComputedStyle($('.player')).transform)).m42;dSize=target.width||home.width*.7;
  if(!sz.w||!sz.h||!scale)return;
  const w=sz.w/scale,h=sz.h/scale;
  camera.fov=2*Math.atan(h/(2*depth))*180/Math.PI;
  camera.setViewOffset(w,h,w*.5-ox/scale,h*.5-oy/scale,w,h);
  camera.updateProjectionMatrix();
  if(renderer){
    dpr=Math.min(devicePixelRatio||1,Math.max(1,Math.sqrt(2400000/(sz.w*sz.h))),high.matches?1.55:2);
    if(cheap)dpr=Math.min(dpr,1);
    if(performanceMode==='balanced')dpr=Math.min(dpr,1);
    renderer.setPixelRatio(dpr);
    renderer.setSize(sz.w,sz.h,false);
  }
  mirror.style.perspective=(depth*scale)+'px';
  mirror.style.perspectiveOrigin=ox+'px '+oy+'px';
  for(const el of [plate,circle]){el.style.left=ox+'px';el.style.top=oy+'px'}
  measureNext=false;dirty=true;
}
function place(el,pos,r){
  const f=scale*depth/(depth-pos.z);
  const size=Math.max(42,r*2*f),x=ox+pos.x*f,y=oy-pos.y*f;
  if(el.style.width!==Math.round(size)+'px'){
    el.style.width=Math.round(size)+'px';el.style.height=Math.round(size)+'px';
  }
  el.style.transform='translate3d('+(x-size/2).toFixed(2)+'px,'+(y-size/2).toFixed(2)+'px,0)';
}
const originRot=new T.Quaternion(),tmp=new T.Quaternion(),angles=new T.Euler(),point=vec();
function tick(now,delta,force=false){
  const m=N(),p=m.p,reduced=m.reduce;
  if(!force&&(!m.inStory||document.hidden||m.theater||m.modal))return;
  if(measureNext)measure();
  if(!sz?.w||!sz.h||!scale)return;
  if(record!==m.index)changeCover(m.index);
  if(!force&&p>=.986&&lastProgress>=.986)return;
  const elapsed=Math.min(Math.max(now-lastTime,.001),.065);
  const idle=Math.abs(p-lastProgress)<.00002&&enter===1&&!m.drag;
  if(!force&&!dirty&&idle&&artTime>=1){
    if(reduced&&!m.playing&&m.time===period&&!pressed.some(Boolean)&&!hover.some(Boolean))return;
    if(now-lastTime<(cheap?.045:(performanceMode==='balanced'?.023:(m.playing?.012:.016))))return;
  }
  if(device&&!activeArt)return;
  if(!start)start=now;
  if(!entering){entering=true;mask.classList.add('started');if(!device)mask.classList.add('ready-css')}
  lastTime=now;lastProgress=p;dirty=false;
  enter=reduced||p>.015?1:clamp((now-start)*1.02);
  const intro=enter===1?0:Math.cos(enter*4.9)*(1-enter)**4;
  pointer.x=lerp(pointer.x,pointer.tx,1-Math.exp(-elapsed*5.2));
  pointer.y=lerp(pointer.y,pointer.ty,1-Math.exp(-elapsed*5.2));
  const a=smooth(.035,.508,p),u=smooth(.08,.9,p);
  const drift=reduced?0:(1-a);
  const time=now;
  shell.position.set((perspective(m)*.5+3*Math.sin(time*.53))*drift+intro*45+a*(sz.w-ox+410*scale)/scale,
    (6.9*Math.sin(time*.88+.41)+pointer.y*4)*drift-31*intro-184*a+23*Math.sin(a*Math.PI),
    -intro*103-a*300);
  shell.rotation.set(-.246+(.029*Math.sin(time*.63)-.073*pointer.y)*drift+.33*a-.085*intro,
    -.304+(.044*Math.cos(time*.61)+.112*pointer.x)*drift+intro*.15-.42*a,
    -.171+(.019*Math.sin(time*.59)+.018*pointer.x)*drift-.32*a-.102*intro,'YXZ');
  shell.updateMatrix();
  // Each leg interpolates through a camera-space point. Perspective is
  // removed once here so the label and its caption agree at every ratio.
  const takeoff=smooth(.024,.442,p),landing=smooth(.486,.876,p);
  const flight=Math.sin(u*Math.PI),pivot=smooth(.04,.51,p);
  const visible=takeoff*(1-landing);
  const lift=245,depthRatio=1-lift/depth;
  const centerX=m.live&&sz.w>780?sz.w*.714:sz.w*.5;
  const centerY=m.live&&sz.w<=780?sz.h*.656:sz.h*.397;
  const radius=m.live?Math.min(sz.h*.222,sz.w*.241):Math.min(sz.h*.236,sz.w*.31);
  const cruise=radius*depthRatio/(207*scale);
  const arc=reduced?0:Math.sin(takeoff*Math.PI)-Math.sin(landing*Math.PI);
  point.copy(localPosition).applyQuaternion(shell.quaternion).add(shell.position);
  label.position.set(
    (point.x-a*(sz.w-ox+410*scale)/scale)*(1-takeoff)+((centerX-ox)*depthRatio*visible+(dx-ox)*landing)/scale+arc*16,
    (point.y+184*a)*(1-takeoff)+((oy-centerY)*depthRatio*visible+(oy-dy)*landing)/scale+Math.abs(arc)*17,
    (point.z+300*a)*(1-takeoff)+lift*visible+Math.abs(arc)*39);
  label.scale.setScalar((1-takeoff)+cruise*visible+landing*dSize/(409*scale));
  angles.set(-.246+(.029*Math.sin(time*.63)-.073*pointer.y)*drift,-.304+(.044*Math.cos(time*.61)+.112*pointer.x)*drift,-.171+(.019*Math.sin(time*.59)+.018*pointer.x)*drift,'YXZ');
  originRot.setFromEuler(angles);
  const tilt=flight*(reduced?0:1);
  tmp.setFromEuler(angles.set(tilt*(.08+.04*Math.sin(now*.61))+.15*arc,-.14*arc-.035*tilt,.055*tilt,'YXZ'));
  label.quaternion.copy(shell.quaternion).slerp(originRot,pivot).slerp(tmp,smooth(.06,.447,p));
  speed=lerp(speed,(m.playing&&!reduced&&!m.drag?-tau/14:0),1-Math.exp(-elapsed*(m.playing?2.3:5)));
  spin+=speed*elapsed*(1-smooth(.32,.49,p));
  if(m.drag)spin=m.drag;
  const z=(Math.atan2(Math.sin(spin),Math.cos(spin)))*(1-smooth(.5,.86,p))-.064*tilt-.13*arc;
  label.updateMatrix();
  if(p<.24){
    place(hits[0],label.position,191);
    [22,104,186].forEach((x,i)=>place(hits[i+1],point.set(x*.985,-225*.985,11).applyMatrix4(shell.matrix),i===1?36:32));
  }
  period=m.time;
  const lcdLive=lcd.draw(records[m.index].name,m.index,clock(m.time),now,m.playing&&!reduced,m.level);
  if(device){
    const d=device;
    d.body.position.copy(shell.position);d.body.quaternion.copy(shell.quaternion);
    d.disc.position.copy(label.position);d.disc.quaternion.copy(label.quaternion);d.disc.scale.copy(label.scale);
    d.print.rotation.z=z;
    d.skin.uniforms.motion.value=z;
    d.skin.uniforms.shift.value=.09*pointer.x+Math.sin(time*.46)*.13*drift;
    if(artTime<1){artTime=clamp(artTime+elapsed*1.88);d.skin.uniforms.mixAmount.value=artTime}
    if(lcdLive)d.screen.needsUpdate=true;
    d.body.visible=a<.992;
    d.discShade.material.opacity=.42+.58*takeoff;
    d.keys[1].mat.map=m.playing?d.capMaps.pause:d.capMaps.play;
    d.keys.forEach(({node},i)=>{
      lights[i]=lerp(lights[i],pressed[i]?-3.6:(hover[i]?2.8:0),1-Math.exp(-elapsed*17));
      node.position.z=1.5+lights[i];node.scale.setScalar(1+.019*lights[i]);
    });
    renderer.render(scene,camera);
    if(frames++===0){mask.classList.add('ready-gl');mask.classList.remove('ready-css')}
    if(frames>14&&frames<170&&delta>48&&document.hasFocus())slow++;
    if(slow>12&&performanceMode==='high'){performanceMode='balanced';measureNext=true}
    if(slow>27&&cheap){fallback();}
  }else{
    plate.style.transform=transform(shell);
    label.rotateZ(z);circle.style.transform=transform(label);
    const control=plate.querySelector('.play');
    if(control&&control.dataset.state!==String(m.playing)){
      control.dataset.state=String(m.playing);
      control.style.backgroundImage='url("'+control.dataset[m.playing?'pause':'play']+'")';
    }
  }
  m.discAngle=spin||.000001;
}
function perspective(){return pointer.x*14}

async function boot(){
  const preload=loadCover(N().index);
  await Promise.allSettled([preload,document.fonts.load('600 16px Geist')]);
  try{
    if(location.protocol==='file:')throw new Error('Use the CSS instrument for local file URLs');
    const gl=canvas.getContext('webgl2',{alpha:true,antialias:true,powerPreference:'high-performance',premultipliedAlpha:true});
    if(!gl)throw new Error('No WebGL2 context');
    const info=gl.getExtension('WEBGL_debug_renderer_info');
    cheap=info&&/swiftshader|llvmpipe|software|basic render/i.test(gl.getParameter(info.UNMASKED_RENDERER_WEBGL));
    renderer=new T.WebGLRenderer({canvas,context:gl,alpha:true,antialias:true});
    renderer.setClearColor(0x000000,0);
    panel=face(cheap?2:2.75);
    device=buildInstrument(scene,renderer,panel,lcd);
    canvas.addEventListener('webglcontextlost',e=>{e.preventDefault();fallback()},{once:true});
  }catch{fallback()}
  changeCover(N().index,true);
  measure();
  player.frames.add(tick);
  player.onMeasure.add(()=>{measureNext=true});
  new ResizeObserver(()=>{measureNext=true}).observe(origin);
  window.addEventListener('pointermove',e=>{
    if(touch.matches||N().reduce||N().p>.52||!N().inStory)return;
    pointer.tx=clamp((e.clientX-ox)/(sz.w*.46),-1,1);
    pointer.ty=clamp((e.clientY-oy)/(sz.h*.6),-1,1);
  },{passive:true});
  document.documentElement.addEventListener('pointerleave',()=>{pointer.tx=pointer.ty=0;dirty=true});
  for(let i=0;i<3;i++){
    const hit=hits[i+1];
    hit.addEventListener('pointerenter',()=>{hover[i]=1;dirty=true});
    hit.addEventListener('pointerleave',()=>{hover[i]=pressed[i]=0;dirty=true});
    hit.addEventListener('pointerdown',()=>{pressed[i]=1;dirty=true});
    for(let type of ['pointerup','pointercancel','blur'])hit.addEventListener(type,()=>{pressed[i]=hover[i]=0;dirty=true});
  }
}
boot();
