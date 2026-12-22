import * as T from 'three';
import {keycap,core,surroundings,softShadow,cableTex} from './finishes.js';

// Convex rounded boxes with separately controlled planar corner and edge radii.
// The UVs run straight across the face so that the screenprinting stays undistorted.
function profile(w,h,depth,r,fillet,arcs=18,steps=5){
  const pos=[],uv=[],ix=[],ns=[];
  const hw=w/2,hh=h/2,hz=depth/2,span=4*(arcs+1);
  const edge=Math.min(fillet,r-.01,depth*.495);
  const corner=(dx,dy,a,b,c,sign)=>{
    for(let n=0;n<=arcs;n++){
      const t=(c+n/arcs)*Math.PI*.5;
      const x=Math.cos(t),y=Math.sin(t);
      const rr=r-edge*(1-Math.cos(a));
      const px=dx+(x*rr),py=dy+(y*rr);
      pos.push(px,py,b);
      ns.push(x*Math.cos(a),y*Math.cos(a),sign*Math.sin(a));
      uv.push(px/w+.5,py/h+.5);
    }
  };
  for(const side of [-1,1])for(let n=0;n<=steps;n++){
    let a=(side===1?n:steps-n)*Math.PI/(2*steps);
    let z=side*(hz-edge+edge*Math.sin(a));
    corner(hw-r,hh-r,a,z,0,side);
    corner(-hw+r,hh-r,a,z,1,side);
    corner(-hw+r,-hh+r,a,z,2,side);
    corner(hw-r,-hh+r,a,z,3,side);
  }
  const last=span*(steps*2+1);
  for(let ring=0;ring<last;ring+=span)for(let n=0;n<span;n++){
    const a=ring+n,b=ring+(n+1)%span;
    ix.push(a,b,b+span,a,b+span,a+span);
  }
  for(let i=1;i<span-1;i++)ix.push(0,i+1,i,last,last+i,last+i+1);
  const g=new T.BufferGeometry();
  g.setAttribute('position',new T.Float32BufferAttribute(pos,3));
  g.setAttribute('normal',new T.Float32BufferAttribute(ns,3));
  g.setAttribute('uv',new T.Float32BufferAttribute(uv,2));g.setIndex(ix);return g;
}
function texture(canvas,anisotropy=4){
  const tex=new T.CanvasTexture(canvas);
  tex.colorSpace=T.SRGBColorSpace;
  tex.anisotropy=anisotropy;return tex;
}
const standard=(color,metalness,roughness,map=null,intensity=1.05)=>new T.MeshStandardMaterial({color,metalness,roughness,map,envMapIntensity:intensity});
const basic=(map)=>new T.MeshBasicMaterial({map});
const plane=(w,h)=>new T.PlaneGeometry(w,h);
function part(parent,g,m,x=0,y=0,z=0){
  const obj=new T.Mesh(g,m);obj.position.set(x,y,z);parent.add(obj);return obj;
}
function box(p,m,w,h,d,r,e,x,y,z,arcs=14,steps=4){
  return part(p,profile(w,h,d,r,e,arcs,steps),m,x,y,z)
}
function cylinder(p,m,r,h,x,y,z,axis='z',r2=r,num=80){
  const obj=part(p,new T.CylinderGeometry(r,r2,h,num),m,x,y,z);
  if(axis==='z')obj.rotation.x=Math.PI/2;
  else if(axis==='x')obj.rotation.z=-Math.PI/2;
  return obj;
}
function collar(p,m,r,t,x,y,z){
  return part(p,new T.TorusGeometry(r,t,8,128),m,x,y,z);
}
function shadow(p,w,h,r,z,dx,dy,a,b){
  const obj=softShadow(w,h,r,a,b);
  const m=new T.MeshBasicMaterial({map:texture(obj.canvas),transparent:true,depthWrite:false});
  return part(p,plane(obj.w,obj.h),m,dx,dy,z)
}
const tau=2*Math.PI;
function cable(body,bright,chrome,graphite){
  const hardware=new T.Group();
  body.add(hardware);
  hardware.position.set(244,117,-24);
  cylinder(hardware,graphite,15,5,1,0,0,'x');
  cylinder(hardware,chrome,14,8,6,0,0,'x');
  cylinder(hardware,graphite,12,4,12,0,0,'x');
  cylinder(hardware,chrome,13.5,27,26.5,0,0,'x',14);
  cylinder(hardware,bright,13.3,31,44,0,0,'x',13.6);
  for(let i=0;i<5;i++){
    cylinder(hardware,i===0?chrome:bright,10-i*.85,4.1,61+i*4.85,0,0,'x',10.4-i*.8,32)
  }
  const coords=[[57,0,0],[87,0,1],[114,9,6],[135,35,10],[143,86,14],[157,128,8],[199,155,2],[248,150,-4],[287,122,-11],[344,87,-23],[404,77,-35],[460,93,-52],[520,154,-55],[650,238,-52],[1460,271,0]];
  const path=new T.CatmullRomCurve3(coords.map(v=>new T.Vector3(...v)));
  const map=texture(cableTex(),4);map.wrapS=map.wrapT=T.RepeatWrapping;map.repeat.set(68,1);
  const cover=standard(0xffffff,.085,.48,map,1.22);
  const cord=part(hardware,new T.TubeGeometry(path,235,6.6,16,false),cover);
  return cord;
}
export function buildInstrument(scene,renderer,faceMap,lcd){
  const env=texture(surroundings(),1);env.mapping=T.EquirectangularReflectionMapping;
  const pmrem=new T.PMREMGenerator(renderer);
  const studio=pmrem.fromEquirectangular(env);
  scene.environment=studio.texture;
  pmrem.dispose();env.dispose();
  const hemi=new T.HemisphereLight(0xf9fdff,0x819ac1,1.04);
  const left=new T.DirectionalLight(0xfffaf7,1.49);left.position.set(-360,680,540);
  const bounce=new T.DirectionalLight(0xc8deff,.6);bounce.position.set(450,-110,-195);
  scene.add(hemi,left,bounce);
  const body=new T.Group();scene.add(body);
  const silver=standard(0xbbc6db,.68,.36);
  const chrome=standard(0xd9e3f4,.91,.15,null,1.46);
  const black=standard(0x212631,.61,.3);
  const satin=standard(0xf2f5fc,.26,.31,null,1.04);
  const ivory=standard(0xf9fbfe,.15,.4);
  const blue=standard(0x1456f9,.24,.24);
  const shadow1=shadow(body,461,500,81,-132,32,-70,.26,41);
  const shadow2=shadow(body,428,496,84,-87,26,-43,.31,22);
  // Aluminum sandwich, dark gasket, clear-cut edge and faceplate.
  box(body,silver,483,548,18,51,8,0,0,-49);
  box(body,chrome,487,552,5.4,51,2.4,0,0,-42.5);
  box(body,black,486,551,3.5,51,1.3,0,0,-39);
  box(body,satin,490,556,23,52,5,0,0,-26);
  box(body,chrome,489,555,3.5,52,1.56,0,0,-15.2);
  box(body,black,485,551,3.7,51,1.23,0,0,-13.8);
  box(body,ivory,489.2,555,13.5,52,5.1,0,0,-7.4);
  const front=basic(texture(faceMap));
  box(body,front,482,548,1,48,.4,0,0,-.16);
  // Screen and keys.
  const screen=texture(lcd.canvas);screen.generateMipmaps=false;screen.minFilter=T.LinearFilter;
  const fac=.985;
  box(body,basic(screen),181.3,52.9,1.2,8.25,.52,-121.5*fac,-225*fac,.66);
  const keys=[],capMaps={};
  for(let t of ['prev','next','play','pause'])capMaps[t]=texture(keycap(t));
  for(let [x,r,t] of [[22,26.5,'prev'],[104,34.4,'play'],[186,26.5,'next']]){
    const key=new T.Group();
    body.add(key);key.position.set(x*fac,-225*fac,1.5);
    const focus=t==='play';
    const mat=focus?blue:ivory;
    cylinder(key,focus?blue:silver,r,3.2,0,0,1.5,'z');
    box(key,mat,r*2,r*2,8,r-.02,3.92,0,0,5.4,19);
    const cap=part(key,new T.CircleGeometry(r-2.3,90),basic(capMaps[t]),0,0,9.43);
    collar(key,focus?standard(0x417aff,.2,.31):ivory,r-1.92,.49,0,0,9.04);
    keys.push({node:key,mat:cap.material});
  }
  // Right edge details and volume rocker.
  box(body,black,5,98,16,4,1.85,244,-90,-26);
  box(body,silver,8,91,13,5,2.91,247,-90,-26);
  for(let i=-3;i<=3;i++)box(body,chrome,2,1.35,8,.48,.32,251.22,-90+i*4.25,-26,3,2);
  for(let j=0;j<6;j++)cylinder(body,black,2.25,2,244.53,-164-j*8.12,-26,'x',2.25,16);
  // Underside connector and perforations.
  box(body,black,40,4,12.2,1.85,1.32,0,-278,-27);
  box(body,chrome,29,4,2,.68,.38,0,-278.5,-27);
  for(let side of [-1,1])for(let j=0;j<8;j++)cylinder(body,black,2.64,3.4,side*(93+j*9),-277,-27,'y',2.74,18);
  cable(body,ivory,chrome,black);
  const disc=new T.Group();scene.add(disc);
  const print=new T.Group();disc.add(print);
  const discShade=shadow(disc,380,380,190,-14,6,-9,.35,12);
  cylinder(print,chrome,207.9,4.2,0,0,-1,'z',208.2,162);
  collar(print,chrome,207,1.61,0,0,1.68);
  cylinder(print,silver,205.16,2.34,0,0,2.28,'z',205.16,162);
  const skin=discInk();
  const artwork=part(print,new T.CircleGeometry(203.88,180),skin,0,0,3.7);
  collar(print,chrome,203.29,.78,0,0,3.75);
  const center=new T.Group();disc.add(center);
  cylinder(center,chrome,31.8,4,0,0,5.9);
  part(center,new T.CircleGeometry(31.9,100),basic(texture(core())),0,0,8.04);
  collar(center,chrome,21.4,.5,0,0,8.9);
  const spindle=part(center,new T.CircleGeometry(13.8,56),basic(texture(core())),0,0,8.12);
  spindle.visible=false;
  return {body,disc,print,center,artwork,screen,shadow1,shadow2,discShade,keys,capMaps,skin};
}

// Printed polycarbonate. Fresnel, diffraction at the rim, a soft strip reflection.
function discInk(){
  return new T.ShaderMaterial({
    uniforms:{cover:{value:null},last:{value:null},mixAmount:{value:1},motion:{value:0},shift:{value:0}},
    vertexShader:`
      varying vec2 val;
      varying vec3 viewDir;
      varying vec3 norm;
      void main() {
        val = uv;
        vec4 p = modelViewMatrix*vec4(position,1.0);
        viewDir = -p.xyz;
        norm = normalMatrix*normal;
        gl_Position=projectionMatrix*p;
      }`,
    fragmentShader:`
      varying vec2 val;
      varying vec3 viewDir;
      varying vec3 norm;
      uniform sampler2D cover;
      uniform sampler2D last;
      uniform float mixAmount;
      uniform float motion;
      uniform float shift;
      void main(){
        vec2 p=(val-.5)*2.0;
        float r=length(p);
        float theta=atan(p.y,p.x)+motion+shift;
        vec3 a=texture2D(cover,val).rgb;
        vec3 b=texture2D(last,val).rgb;
        float blend=smoothstep(.0, .45, mixAmount*1.48-r*.96);
        vec3 base=mix(b,a,blend);
        float fresnel=pow(1.-clamp(dot(normalize(viewDir),normalize(norm)),0.,1.),2.);
        float reflectivity=.18*pow(abs(sin(theta-.47)),26.)+.09*pow(abs(sin(theta+1.38)),10.);
        vec3 diffraction=.5+.5*cos(vec3(.3,2.39,4.49)+theta*3.2+r*3.);
        float edge=smoothstep(.974,.99,r);
        float inner=1.-smoothstep(.166,.193,r);
        float arc=pow(abs(sin(theta+.33)),33.);
        vec3 col=base*(.99+reflectivity*.17)+vec3(.97,.98,1.)*(fresnel*.8+arc*.052);
        col=mix(col,vec3(.53,.61,.72),.54*edge+.34*inner);
        col+=diffraction*(.018+.36*edge+.18*inner)*(.72+sin(theta*7.)*.5);
        col+=vec3(.96,.98,1.)*reflectivity*(.046+.8*edge+.93*inner);
        col+=.019*sin(r*620.)*(edge+inner);
        col*=.95+.05*smoothstep(.151,.23,r);
        gl_FragColor=vec4(col,1.);
        #include <colorspace_fragment>
      }`
  });
}
