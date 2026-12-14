const {onnx}=require('onnx-proto'),fs=require('fs');
const model=onnx.ModelProto.decode(fs.readFileSync(process.argv[2]));
const g=model.graph;
console.log(g.input.map(i=>i.name).slice(0,7),g.output.map(i=>i.name).slice(0,6));
for(let i=2;i<6;i++){
 const name='/model/decoder/layers.'+i+'/encoder_attn/Softmax_output_0';
 if(!g.node.some(n=>n.output.includes(name)))throw Error(name);
 g.output.push({name,type:{tensorType:{elemType:1,shape:{dim:[{dimParam:'batch_heads'},{dimParam:'target_tokens'},{dimParam:'source_tokens'}]}}}});
}
const init=name=>g.initializer.find(v=>v.name===name);
const weights=init('model.shared.weight_quantized');
if(weights.rawData.length!==60716*512 || init('model.shared.weight_zero_point').int32Data[0]!==128)throw Error('unexpected model');
const scale=Buffer.alloc(4);scale.writeFloatLE(init('model.shared.weight_scale').floatData[0]);
fs.writeFileSync(process.argv[4],Buffer.concat([scale,init('final_logits_bias').rawData,weights.rawData]));
const last=g.node.find(n=>n.name==='/lm_head/MatMul').input[0];
g.node=g.node.filter(n=>!['/lm_head/MatMul','/Add'].includes(n.name)&&!n.output[0].startsWith('model.shared.weight_transposed'));
g.initializer=g.initializer.filter(n=>n.name!=='final_logits_bias');
g.output[0].name=last;
g.output[0].type.tensorType.shape.dim[2]={dimValue:512};
fs.writeFileSync(process.argv[3],onnx.ModelProto.encode(model).finish());
