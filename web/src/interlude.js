// Paint the filaments only while the travelling CD is visible.
import {records,clamp} from './catalog.js';

const ease=x=>{const t=clamp(x);return t*t*(3-2*t)};
const phase=(a,b,p)=>ease((p-a)/(b-a));
const pi=Math.PI;
export function interlude({frames,state:s}){
  const node=document.querySelector('.interlude');
  const canvas=node.querySelector('canvas'),c=canvas.getContext('2d');
  const copy=node.querySelector('.record-title');
  let last=0,lastP=-1,lastIndex=-1,w=0,h=0,alpha=0;
  const measure=()=>{w=0};
  new ResizeObserver(measure).observe(node);
  function size(){
    const box=canvas.getBoundingClientRect();
    w=Math.ceil(box.width);h=Math.ceil(box.height);
    const scale=Math.min(1.6,devicePixelRatio||1);
    canvas.width=w*scale;canvas.height=h*scale;
    c.setTransform(scale,0,0,scale,0,0);
  }
  function tick(now){
    const p=s.p;
    const exposure=!s.reduce&&s.inStory&&!s.live?phase(.195,.409,p)*(1-phase(.544,.740,p)):0;
    if(!exposure&&!alpha)return;
    if(!exposure){node.style.opacity=0;alpha=0;return}
    if(now-last<.028&&Math.abs(p-lastP)<.0001&&s.index===lastIndex)return;
    lastP=p;lastIndex=s.index;last=now;
    if(!w)size();
    alpha=exposure;
    const exit=phase(.536,.659,p),intro=phase(.256,.416,p);
    node.style.opacity=exposure.toFixed(4);
    copy.style.opacity=(intro*(1-exit)).toFixed(4);
    copy.style.transform='translate3d(0,'+((1-intro)*34-exit*23).toFixed(2)+'px,0)';
    if(!c||!w||!h)return;
    c.clearRect(0,0,w,h);
    const phaseShift=now*.59+4*p, relief=h*(.29+.04*Math.sin(now*.71))*exposure;
    const grain=Math.ceil(w/7),density=w<560?17:26;
    // A travelling packet of fine filaments, quiet at the outer margins.
    const glow=c.createLinearGradient(0,0,w,0),accent=records[s.index].accent;
    for(const [t,col] of [[0,accent+'13'],[.13,accent],[.32,'#f5fbff'],[.675,'#f5fbff'],[.87,accent],[1,accent+'28']])glow.addColorStop(t,col);
    c.globalCompositeOperation='lighter';
    c.strokeStyle=glow;
    for(let j=0;j<density;j++){
      const t=(j/(density-1)-.5)*2,k=t*1.04;
      c.beginPath();
      c.globalAlpha=.115+.21*Math.exp(-8*(t+.52)**2);
      c.lineWidth=j===Math.round(density*.24)?1.32:.84;
      for(let i=0;i<=grain;i++){
        const x=i/grain,theta=x*pi*4;
        const wave=Math.sin(theta-phaseShift+k)*.7+Math.sin(theta*1.5+phaseShift*.54-t*.76)*.25;
        const y=h*.5+relief*(.44+.56*Math.sin(x*pi))*(wave+.31*t);
        if(!i)c.moveTo(0,y);else c.lineTo(x*w,y);
      }
      c.stroke();
    }
  }
  if(!c)canvas.hidden=true;
  frames.add(tick);
}
