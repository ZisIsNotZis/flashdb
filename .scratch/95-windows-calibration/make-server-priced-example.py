"""Generate the reviewable whole-intent example; no database processes."""
import json
from pathlib import Path
root=Path(__file__).resolve().parents[2]/"examples"
def write(name,value):
    (root/name).write_text(json.dumps(value,ensure_ascii=False,indent=2)+"\n",encoding="utf-8")
def field(kind): return {"type":kind}
def entity(fields,unique=None):
    return {"fields":{k:field(v) for k,v in fields.items()},**({"unique":unique} if unique else {})}
schema={"version":1,"entities":{
    "Product":entity({"sku":"text","price":"integer","stock":"integer"},{"sku":["sku"]}),
    "Order":entity({"order_no":"text","total":"integer"},{"order_no":["order_no"]}),
    "Line":entity({"order_ref":"integer","line_no":"integer","sku":"text","qty":"integer","unit_price":"integer","total":"integer"},{"order_line":["order_ref","line_no"]}),
    "Rejected":entity({"order_no":"text","stock_seen":"integer"}),
}}
schema["entities"]["Line"]["fields"]["order_ref"]={"type":"reference","target":"Order"}
write("server-priced-order-schema.json",schema)
write("server-priced-order-seed.json",{"mutations":[{"op":"insert","entity":"Product","row":{"sku":"A","price":125,"stock":10}},{"op":"insert","entity":"Product","row":{"sku":"B","price":240,"stock":20}}]})
param=lambda key:{"param":key}
var=lambda key,path="": {"var":key,**({"path":path} if path else {})}
item=lambda key:{"item":"/"+key}
program={"params":{"order_no":"O-1","lines":[{"sku":"A","qty":2},{"sku":"B","qty":3},{"sku":"A","qty":1}]},"steps":[
    {"op":"insert","entity":"Order","row":{"order_no":param("order_no"),"total":{"value":0}},"bind":"order"},
    {"op":"set","name":"total","value":{"value":0}},
    {"op":"for_each","source":param("lines"),"steps":[
        {"op":"read_one","entity":"Product","where":{"sku":item("sku")},"select":["sku","price","stock","_ref"],"bind":"product"},
        {"op":"set","name":"line_total","value":{"multiply":[var("product","/price"),{"positive":item("qty")}] }},
        {"op":"adjust_one","entity":"Product","where":{"sku":item("sku")},"field":"stock","delta":{"negate":{"positive":item("qty")}},"after_at_least":{"value":0}},
        {"op":"insert","entity":"Line","row":{"order_ref":var("order"),"line_no":{"ordinal":True},"sku":item("sku"),"qty":{"positive":item("qty")},"unit_price":var("product","/price"),"total":var("line_total")}},
        {"op":"set","name":"total","value":{"add":[var("total"),var("line_total")]}}
    ]},
    {"op":"adjust","entity":"Order","reference":var("order"),"field":"total","delta":var("total")}
],"on_condition_miss":[
    {"op":"read_one","entity":"Product","where":{"sku":{"value":"A"}},"select":["stock"],"bind":"original"},
    {"op":"insert","entity":"Rejected","row":{"order_no":param("order_no"),"stock_seen":var("original","/stock")}}
],"returning":{
    "order":{"find":{"entity":"Order","where":{"order_no":param("order_no")},"select":["_ref","order_no","total"],"order_by":["order_no"],"limit":1}},
    "lines":{"needs":["order"],"find":{"entity":"Line","join":{"from":"order","on":{"order_ref":"_ref"}},"select":["line_no","sku","qty","unit_price","total"],"order_by":["line_no"],"limit":1000}}
}}
write("server-priced-order.json",program)
