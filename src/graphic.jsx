import React from 'react';
import {AbsoluteFill, Composition, registerRoot, useCurrentFrame, useVideoConfig, interpolate, spring} from 'remotion';
import recipe from './recipe.json';

const {width,height,len,fps,template,props:p}=recipe;
const accent='#BFEA80';
function Card(){
  const frame=useCurrentFrame();
  const config=useVideoConfig();
  const enter=(delay)=>spring({fps:config.fps,frame:frame-Math.round(delay*config.fps),config:{damping:22,stiffness:130}});
  const scale=Math.min(width/1920,height/1080);
  const measurement=template==='measurement_comparison';
  return <AbsoluteFill style={{background:'#102C2C',alignItems:'center',justifyContent:'center',fontFamily:'Arial, sans-serif',color:'#F6F1DE'}}>
    <div style={{position:'absolute',width:1560,transform:'scale('+scale+')'}}>
      <div style={{height:6,width:1560*enter(0),background:accent}}/>
      <div style={{fontSize:30,letterSpacing:6,color:accent,fontWeight:700,marginTop:40,opacity:enter(0)}}>{p.label||(measurement?'MEASUREMENTS':'CHAPTER')}</div>
      <div style={{fontWeight:700,letterSpacing:-3,fontSize:Math.min(112,2550/p.title.length),margin:'26px 0 60px',transform:'translateY('+(1-enter(0))*30+'px)',opacity:enter(0)}}>{p.title}</div>
      {measurement ? <>
        <div style={{display:'flex',gap:100}}>{[p.original,p.revised].map((v,i)=>
          <div key={i} style={{flex:1,opacity:enter(.12+i*.14),color:i?accent:'#F6F1DE'}}>
            <div style={{fontSize:30,letterSpacing:3}}>{i?'REVISED':'ORIGINAL'}</div>
            <div style={{fontSize:116,fontWeight:700,marginTop:14}}>{v} <span style={{fontSize:54}}>{p.unit}</span></div>
            <div style={{height:10,background:'#38534F',margin:'36px 0 18px'}}>
              <div style={{height:10,background:'currentColor',width:(enter(.15+i*.14)*interpolate(v,[p.minimum,p.maximum],[0,100]))+'%',position:'relative'}}>
                <div style={{position:'absolute',right:-6,top:-13,width:12,height:36,background:'currentColor'}}/>
              </div>
            </div>
            <div style={{fontSize:28,display:'flex',justifyContent:'space-between'}}><span>{p.minimum}</span><span>{p.maximum}</span></div>
          </div>)}</div>
      </> : <div style={{fontSize:52,opacity:enter(.15)}}>{p.subtitle}</div>}
    </div>
  </AbsoluteFill>
}
registerRoot(()=> <Composition id="Card" component={Card} width={width} height={height} fps={fps} durationInFrames={len}/>);

