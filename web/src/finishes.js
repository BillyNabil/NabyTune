// Instrument surfaces. All dimensions are in the deck's own 490 × 556 space.
export function paint(w,h,scale,draw){
  const el=document.createElement('canvas');el.width=Math.round(w*scale);el.height=Math.round(h*scale);
  const c=el.getContext('2d'); c.scale(scale,scale); c.translate(w/2,h/2);
  draw(c,w,h);return el;
}
function color(g,stops){stops.forEach((x,i)=>Array.isArray(x)?g.addColorStop(x[0],x[1]):g.addColorStop(i/(stops.length-1),x));return g}
function grad(c,x,y,u,v,...stops){return color(c.createLinearGradient(x,y,u,v),stops)}
function radial(c,x,y,r,...stops){return color(c.createRadialGradient(x,y,0,x,y,r),stops)}
function rect(c,x,y,w,h,r,fill,stroke,width=1){
  c.beginPath();c.roundRect(x-w/2,y-h/2,w,h,r);
  if(fill){c.fillStyle=fill;c.fill()}
  if(stroke){c.strokeStyle=stroke;c.lineWidth=width;c.stroke()}
}
function circle(c,x,y,r,fill,stroke,width=1) {
  c.beginPath();c.arc(x,y,r,0,Math.PI*2);
  if(fill){c.fillStyle=fill;c.fill()}
  if(stroke){c.strokeStyle=stroke;c.lineWidth=width;c.stroke()}
}
function line(c,x,y,a,b,col,w=1){
  c.strokeStyle=col;c.lineWidth=w;c.beginPath();c.moveTo(x,y);c.lineTo(a,b);c.stroke();
}
function label(c,x,y,text,size,weight='500',col='#4b535d',align='center',face='Geist, sans-serif') {
  c.font=weight+' '+size+'px '+face;c.fillStyle=col;c.textAlign=align;c.textBaseline='middle';c.fillText(text,x,y);
}
function spectrum(c,x=0,y=0,offset=0){
  return color(c.createConicGradient(offset,x,y),['#a0a8b3','#f4f9fc','#c6cfdf','#727f91','#e8eefb','#fff','#7b8695','#dce5ef','#f4f7fa','#7a8799','#e4edf9','#fff','#a0a8b3']);
}
function grain(c,amplitude){
  const w=c.canvas.width,h=c.canvas.height;
  const image=c.getImageData(0,0,w,h),data=image.data;
  let seed=98471;
  for(let i=0;i<data.length;i+=4){
    seed=(seed*16807)%2147483647;
    let v=(seed/2147483647-.5)*amplitude;
    data[i]+=v; data[i+1]+=v; data[i+2]+=v;
  }
  c.putImageData(image,0,0);
}
function screw(c,x,y,r,theta){
  c.save();c.translate(x,y);c.rotate(theta);
  circle(c,0,0,r+1.2,'#fff');
  circle(c,0,0,r+.7,'#878d95');
  circle(c,0,0,r,spectrum(c));
  circle(c,0,0,r-.85,'#b6c0cf88');
  line(c,-r*.58,0,r*.58,0,'#5c6572',1.55);
  line(c,0,-r*.58,0,r*.58,'#5c6572',1.55);
  c.restore();
}
function recess(c,x,y,w,h,r){
  c.save();c.translate(x,y);
  rect(c,0,1,w+2,h+3,r+1,'#ffffffec');
  rect(c,0,0,w+1,h+1,r,grad(c,0,-h/2,0,h/2,'#8694a2','#d8dfe8','#fff'));
  rect(c,0,-.4,w-3,h-3,r-2,grad(c,-w*.3,-h*.47,w*.3,h*.5,'#080e19','#434d61','#30394c','#828c96'));
  c.restore();
}
export function face(res=2.75){
  return paint(490,556,res,(c)=>{
    rect(c,0,0,494,562,35,grad(c,-217,-274,170,278,'#ffffff','#f3f5fa','#e7eaf0','#f7f9fe','#d5dae4'));
    rect(c,0,0,481,547,50,null,grad(c,0,-260,0,260,'#fafbff','#ffffff66','#d6dae1'),1.2);
    rect(c,0,0,474,540,47,null,grad(c,-210,-238,210,260,'#f4f6f9','#e8e9ed66','#ffffff72'),.7);
    c.save();c.translate(0,-44);
    // Embossed rim, acrylic cover reveal and an inner contact shadow.
    circle(c,0,1.8,224.1,'#ffffffd6');
    circle(c,0,0,224,grad(c,0,-224,0,224,'#909dab','#c4c9d1','#fff'));
    circle(c,0,0,222.7,grad(c,-160,-184,142,210,'#f7faff','#c4cbd6','#fdfdfd'));
    circle(c,0,0,221.6,grad(c,-152,-182,120,183,'#858e9d','#d8dfe8','#8a929d','#c9d5e1'));
    circle(c,0,0,219.7,'#616875');
    circle(c,0,0,218.6,grad(c,-95,-210,70,210,'#212e40','#161d2e','#727c90'));
    circle(c,0,0,216.6,spectrum(c,0,0,-.35));
    circle(c,0,0,213.8,grad(c,0,-209,0,209,'#182135','#505968','#eff4fd'));
    circle(c,0,0,211.9,'#121a28');
    circle(c,0,0,209.8,radial(c,0,0,211,'#40444b','#777f8e','#d9e0e9','#222734'));
    c.restore();
    // A fine angled perforation pattern at the upper right.
    for(let i=0;i<6;i++)for(let j=0;j<12;j++){
      if((j<1&&i<1)||(i>2&&j<i-1)||(j>=10&&i<2))continue;
      const x=162+5.28*j+(i%2)*2.64,y=-243+5.05*i;
      circle(c,x,y+.67,1.65,'#fff');
      circle(c,x,y,1.47,grad(c,x,y-1,x,y+1.4,'#414954','#89919c'));
    }
    // Manufacturer's mark.
    c.save();c.translate(-201,-235);
    circle(c,0,0,15,null,'#424e60',2.5);c.beginPath();c.moveTo(-9,0);
    c.bezierCurveTo(-6,0,-5,-5,-3,-5);c.bezierCurveTo(0,-5,0,5,3,5);c.bezierCurveTo(5,5,6,0,9,0);
    c.lineCap='round';c.lineWidth=2.6;c.strokeStyle='#424e60';c.stroke();c.restore();
    label(c,-180,-234,'NabyTune',11.8,'750','#424e60','left');
    screw(c,-215,145,4.8,.18);screw(c,215,145,4.8,1.21);
    rect(c,-167,144,39,4.2,3,'#b6bfc9');
    rect(c,-167,144,37.75,3,3,'#1861ff');
    label(c,175,144,'NT–01',9.2,'600','#687080');
    // Control panel.
    line(c,-221,185,221,185,'#fafbfd',1.4);line(c,-221,184.3,221,184.3,'#bcc3cf',.8);
    recess(c,-121.5,225,192,62,12.3);
    for(let [x,r] of [[22,27.6],[104,35.25],[186,27.6]]){
      circle(c,x,225,r+3.6,grad(c,x,190,x,260,'#a2a9b5','#e9eff6','#fff'));
      circle(c,x,225,r+2.5,grad(c,x,190,x,260,'#626e7f','#737e8e','#c5cfdd'));
      circle(c,x,225,r+1.3,'#222b3a');
      circle(c,x,225,r-1,'#646d7b');
    }
    grain(c,6.2);
  });
}
export function display(){
  const canvas=paint(184,54,3,()=>{}),c=canvas.getContext('2d');
  let key='';
  return {canvas,draw(name,idx,sec,t,playing,level){
    let stamp=[name,idx,sec,playing,playing?Math.round(t*12):''].join(',');
    if(stamp===key)return false;
    key=stamp;
    const digits='Geist, monospace';
    rect(c,0,0,184,54,9,grad(c,-35,-27,18,27,'#111c2c','#1f2c3c','#0a1526'));
    rect(c,0,-6,182,42,8,grad(c,-55,-27,15,19,'#ffffff0c','#ffffff04','#ffffff00'));
    label(c,-78,-7.6,name,name.length>=13?11.9:16.6,'600','#f1f8ff','left');
    label(c,-78,11.2,'0'+(idx+1)+'  /  03',9.5,'500','#bbccdf','left',digits);
    label(c,77,-8,sec,12.7,'540','#ebf4ff','right',digits);
    for(let j=0;j<26;j++){
      const bar=playing?Math.round(2+5*Math.abs(Math.sin(t*6.3+j*.46)+Math.sin(j*.27-t*3.1)*.64)+3*level):Math.round(2+7*Math.abs(Math.sin(.81*j)*Math.cos(.26*j)));
      rect(c,-17+j*3.74,16.5-bar*.5,2.2,bar,.85,j<6?'#f4fbff':'#84caff');
    }
    return true;
  }};
}
export function keycap(type){
  return paint(80,80,3,(c)=>{
    const blue=type==='play'||type==='pause';
    circle(c,0,0,42,blue?grad(c,-13,-39,13,38,'#508dff','#2871ff','#0653ed','#1047ce'):grad(c,-13,-39,11,39,'#ffffff','#f8faff','#e6ebf2','#d2d8e3'));
    c.fillStyle=blue?'#fff':'#253041';
    c.save();
    if(type==='prev')c.scale(-1,1);
    if(type==='pause'){
      rect(c,-7,0,8,27,2.75,'#fff');rect(c,7,0,8,27,2.75,'#fff');
    } else {
      if(blue)c.translate(2,0);
      else {rect(c,13,0,5,26,2.3,c.fillStyle);c.translate(-2,0);c.scale(.89,.89)}
      c.beginPath();c.moveTo(-10,-12);c.quadraticCurveTo(-10,-17,-5.5,-14.4);c.lineTo(14,-2.8);c.quadraticCurveTo(18,0,14,2.8);c.lineTo(-5.5,14.4);c.quadraticCurveTo(-10,17,-10,12);c.closePath();c.fill();
    }
    c.restore();
  });
}
export function core(){
  return paint(80,80,3,c=>{
    circle(c,0,0,40,spectrum(c,0,0,.36));
    circle(c,0,0,39.35,radial(c,0,0,40,'#d4dae3','#c6cfd9','#c5cbd9a1'));
    circle(c,0,0,37.1,null,'#ffffffcc',.65);
    circle(c,0,0,35.4,null,'#5f6c84',.88);
    circle(c,0,0,33.8,spectrum(c,0,0,-.44));
    circle(c,0,0,31,null,'#f9fafc',.75);
    circle(c,0,0,29.6,null,'#667080',.9);
    circle(c,0,0,27,grad(c,0,-27,0,27,'#272e3e','#636b79','#e0e6ec'));
    circle(c,0,0,24.9,'#0c121f');
    circle(c,0,0,22.6,grad(c,-12,-22,17,17,'#566175','#131b2a','#070a11'));
    circle(c,0,0,19.6,spectrum(c));
    circle(c,0,0,18.4,radial(c,-3,-2.5,22,'#fff','#eeeef2','#b4bfd1'));
    for(let r=6;r<18;r+=.89)circle(c,0,0,r,null,'#242e5c16',.26);
    circle(c,0,0,5,'#929baa');
    circle(c,0,0,4.35,spectrum(c));
    grain(c,4);
  });
}
export function surroundings(){
  return paint(1024,512,1,(c)=>{
    rect(c,0,0,1024,512,0,grad(c,0,-255,0,255,'#f8fdff','#abc7fc','#d0dcf6','#333f53','#a4b8da'));
    for(let [x,y,w,h,a,ink] of [[-405,120,180,190,-.1,'#233359'],[-405,57,40,248,-.3,'#fff'],[10,30,35,468,.56,'#121927'],[-125,0,129,115,.15,'#fff'],[-95,72,84,10,.15,'#fafafa'],[96,35,75,200,-.29,'#182347'],[143,45,46,284,-.29,'#fff'],[310,8,160,298,-.47,'#fff'],[427,33,14,290,.16,'#fff'],[475,2,57,234,.1,'#43537a']]){
      c.save();c.translate(x,y);c.rotate(a);rect(c,0,0,w,h,9,ink);c.restore();
    }
  });
}
export function softShadow(w,h,r,opacity=.45,blur=24,offset=0){
  let extra=blur*4+Math.abs(offset)*2;
  const canvas=paint(w+extra,h+extra,1,(c)=>{
    c.filter='blur('+blur+'px)';
    rect(c,0,offset,w,h,r,'rgba(7,27,64,'+opacity+')');
  });
  return {canvas,w:w+extra,h:h+extra};
}
export function cableTex(){
  return paint(128,128,2,(c)=>{
    rect(c,0,0,128,128,0,'#d2e4ff');
    for(let i=-20;i<=20;i++){
      line(c,-65,i*8-60,65,i*8+60,'#a9bee0',1.8);
      line(c,-65,i*8+60,65,i*8-60,'#f3f7ff',2.3);
    }
  });
}
