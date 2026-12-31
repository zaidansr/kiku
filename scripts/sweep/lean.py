"""lean.py <model dir>: drop the cross-attention outputs from the decoders."""
import pathlib, sys
import onnx

for name, keep in (("start.onnx", 25), ("step.onnx", 13)):
    path = pathlib.Path(sys.argv[1]) / name
    model = onnx.load(path)
    dropped = [o.name for o in model.graph.output[keep:]]
    del model.graph.output[keep:]
    onnx.save(model, path)
    print(name, "dropped", dropped)
