import Foundation
import PDFKit
import AppKit
guard let doc = PDFDocument(url:URL(fileURLWithPath:CommandLine.arguments.dropFirst().first ?? "qa/technical-review.pdf")) else {fatalError("Failed to load PDF")}
let count=doc.pageCount
let width=190
let height=270
let cols=5
let rows=(count+cols-1)/cols
let size=NSSize(width: width*cols,height: height*rows)
let image=NSImage(size:size)
image.lockFocus()
NSColor.lightGray.setFill()
NSRect(origin:.zero,size:size).fill()
for i in 0..<count {
  let page=doc.page(at:i)!
  let text=page.string ?? ""
  let start=text.split(separator:"\n").dropFirst().prefix(2).joined(separator:" ").prefix(60)
  print(i+1, text.count, start)
  let t=page.thumbnail(of:NSSize(width:width-4, height:height-4),for:.mediaBox)
  t.draw(in:NSRect(x:(i%cols)*width+2,y:(rows-1-i/cols)*height+2,width:width-4,height:height-4))
}
image.unlockFocus()
let png=NSBitmapImageRep(data:image.tiffRepresentation!)!.representation(using:.png,properties:[:])!
try! png.write(to:URL(fileURLWithPath:"qa/contact.png"))
print("Pages",count)
let cover = doc.page(at:0)!.thumbnail(of:NSSize(width:445,height:630),for:.mediaBox)
let preview=NSBitmapImageRep(data:cover.tiffRepresentation!)!.representation(using:.png,properties:[:])!
try! preview.write(to:URL(fileURLWithPath:"qa/cover.png"))
let links=(0..<doc.pageCount).flatMap{doc.page(at:$0)!.annotations}.filter{$0.type=="Link"}
print("Internal links",links.filter{($0.action as? PDFActionGoTo)?.destination.page != nil}.count,"web links",links.filter{$0.url != nil}.count)
