const {bundle}=require('@remotion/bundler');
const {renderMedia,selectComposition}=require('@remotion/renderer');
const path=require('node:path');
(async()=>{
  const serveUrl=await bundle({entryPoint:path.join(__dirname,'graphic.jsx'),outDir:path.join(__dirname,'bundle'),enableCaching:false});
  const browserExecutable=process.argv[2];
  const composition=await selectComposition({serveUrl,id:'Card',browserExecutable});
  await renderMedia({serveUrl,composition,codec:'h264',crf:16,browserExecutable,concurrency:2,outputLocation:process.argv[3]});
})().catch(e=>{console.error(e);process.exitCode=1});

