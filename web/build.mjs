import {build} from 'esbuild';
import {readFile,writeFile,cp,mkdir} from 'node:fs/promises';
import {icons} from './src/icons.js';
import {layouts,wrapList,appViews} from './src/catalog.js';
const read=p=>readFile(p,'utf8');
await mkdir('dist',{recursive:true});
await cp('assets','dist/assets',{recursive:true,force:true});
await Promise.all([
  build({entryPoints:{'app':'src/main.js','instrument':'src/deck.js'},bundle:true,minify:true,logLevel:'warning',format:'iife',target:['chrome100','firefox105','safari16'],legalComments:'linked',outdir:'dist'}),
  build({entryPoints:['src/styles.css'],bundle:true,minify:true,loader:{'.woff2':'dataurl'},external:['../assets/*.webp'],outfile:'dist/site.css',target:['chrome100','firefox105','safari16']})
]);
await writeFile('dist/site.css',(await read('dist/site.css')).replaceAll('../assets/','assets/'));
const domain=process.env.VERCEL_PROJECT_PRODUCTION_URL;
const origin=domain&&/^[a-z0-9.-]+$/i.test(domain)?'https://'+domain+'/':'';
const product={
  '@context':'https://schema.org','@type':'SoftwareApplication',
  name:'NabyTune',operatingSystem:'Windows 11',applicationCategory:'MultimediaApplication',
  softwareVersion:'0.4.0',isAccessibleForFree:true,
  offers:{'@type':'Offer',price:'0',priceCurrency:'USD'},
  ...(origin?{url:origin,image:origin+'assets/film/poster.jpg'}:{}),
  downloadUrl:'https://github.com/BillyNabil/NabyTune/releases/tag/v0.4.0',
  author:{'@type':'Person',name:'BillyNabil',url:'https://github.com/BillyNabil'}
};
const inserts={
  origin,canonical:origin?'<meta property="og:url" content="'+origin+'">\n  <link rel="canonical" href="'+origin+'">':'',
  product:JSON.stringify(product),
  logo:'<a href="#home" class="logo" aria-label="NabyTune home"><span class="logomark">'+icons.mark+'</span><span>NabyTune</span></a>',
  layouts:layouts.map(([id,label,icon],i)=>'<button type="button" data-layout="'+id+'" aria-pressed="'+(!i)+'">'+icons[icon]+'<span>'+label+'</span></button>').join(''),
  wraps:wrapList.map(([name,alt],i)=>'<button class="print" data-print="'+i+'" type="button" tabindex="'+(i?-1:0)+'" aria-label="'+(i?'Select ':'Enlarge ')+name+' design"><img width="800" height="1000" src="assets/gallery/'+name.toLowerCase()+'.webp" alt="'+alt+'" decoding="async" loading="lazy" draggable="false"></button>').join(''),
  views:appViews.map(([file,name],i)=>'<button type="button" data-view="'+i+'" aria-pressed="'+(!i)+'">'+name+'</button>').join(''),
  controls:'<div class="transport"><button type="button" data-skip="-1" aria-label="Previous track">'+icons.prev+'</button><button type="button" data-play aria-label="Play">'+icons.play+'</button><button type="button" data-skip="1" aria-label="Next track">'+icons.next+'</button></div>',
  clock:'<span class="elapsed" data-elapsed>0:00</span><input type="range" min="0" max="1000" step="1" value="0" aria-label="Seek in track" class="seek"><span class="duration" data-duration>3:56</span>',
  installer:'https://github.com/BillyNabil/NabyTune/releases/download/v0.4.0/NabyTune-Setup.exe',
  portable:'https://github.com/BillyNabil/NabyTune/releases/download/v0.4.0/NabyTune-portable.zip',
  source:'https://github.com/BillyNabil/NabyTune',
};
const html=(await read('src/index.html')).replace(/\{\{(\w+)\}\}/g,(_,key)=>{
  if (key in inserts) return inserts[key];
  if (key in icons) return icons[key];
  throw Error('Template key '+key);
});
await writeFile('dist/index.html',html);
await writeFile('dist/favicon.svg','<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"><rect fill="#1856fd" width="48" height="48" rx="24"/><path d="M9 24C14 24 14 15 19 15S24 33 29 33 34 24 39 24" stroke="white" stroke-linecap="round" stroke-width="4" fill="none"/></svg>');
console.log('Built NabyTune in dist/');
