import http from 'node:http';
import {createReadStream,existsSync,statSync} from 'node:fs';
import {resolve,sep,extname} from 'node:path';
import {spawn,spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';

const types={'.css':'text/css','.js':'application/javascript','.html':'text/html','.webp':'image/webp','.png':'image/png','.svg':'image/svg+xml','.jpg':'image/jpeg','.mp3':'audio/mpeg','.mp4':'video/mp4','.woff2':'font/woff2','.txt':'text/plain'};
export function createLocalServer(root=resolve('dist')){
  return http.createServer((req,res)=>{
    try{
      if(req.method!=='GET'&&req.method!=='HEAD'){res.writeHead(405,{Allow:'GET, HEAD'}).end();return}
      let u=decodeURIComponent(new URL(req.url,'http://localhost').pathname);
      if(u==='/')u='/index.html';
      const file=resolve(root,'.'+u);
      if(!file.startsWith(root+sep)||!existsSync(file)||!statSync(file).isFile()){res.writeHead(404).end('Not found');return}
      const n=statSync(file).size,range=/^bytes=(\d*)-(\d*)$/.exec(req.headers.range||'');
      let start=0,end=n-1;
      if(range){
        if(range[1]){
          start=Number(range[1]);
          if(range[2])end=Math.min(Number(range[2]),end);
        }else start=Math.max(0,n-Number(range[2]));
        if(start>end||start>=n){res.writeHead(416,{'Content-Range':'bytes */'+n}).end();return}
        res.setHeader('Content-Range','bytes '+start+'-'+end+'/'+n);
      }
      res.writeHead(range?206:200,{'Content-Type':types[extname(file)]||'application/octet-stream','Content-Length':end-start+1,'Accept-Ranges':'bytes','Cache-Control':'no-cache','Referrer-Policy':'strict-origin-when-cross-origin','X-Content-Type-Options':'nosniff'});
      if(req.method==='HEAD'){res.end();return}
      const stream=createReadStream(file,{start,end});
      res.once('close',()=>stream.destroy());
      stream.on('error',()=>res.end()).pipe(res);
    }catch{res.writeHead(400).end('Bad request')}
  });
}

if(process.argv[1]&&resolve(process.argv[1])===fileURLToPath(import.meta.url)){
  process.chdir(fileURLToPath(new URL('.',import.meta.url)));
  const serve=process.argv.includes('--serve'),open=process.argv.includes('--open');
  if(!serve){
    const b=spawnSync(process.execPath,['build.mjs'],{stdio:'inherit'});
    if(b.status!==0)process.exit(b.status??1);
  }
  if(!existsSync('dist/index.html'))throw Error('Missing dist/index.html. Run npm run build first.');
  const server=createLocalServer();
  server.listen(open?0:Number(process.env.PORT||4176),'127.0.0.1',()=>{
    const url='http://127.0.0.1:'+server.address().port+'/';
    console.log('NabyTune   '+url+'\nStop with Ctrl+C');
    if(open&&process.platform==='win32'){
      const browser=spawn('rundll32.exe',['url.dll,FileProtocolHandler',url],{detached:true,windowsHide:true,stdio:'ignore'});
      browser.on('error',()=>console.log('Open the address above in a browser.'));
      browser.unref();
    }
  });
}
