"""Independent interoperability check. Use the official MaterialX 1.39 Python package."""
from pathlib import Path
import sys
import MaterialX as mx

def check(directory):
    library = mx.createDocument()
    mx.loadLibraries(mx.getDefaultDataLibraryFolders(), mx.getDefaultDataSearchPath(), library)
    count = 0
    for path in sorted(directory.glob('*.mtlx')):
        doc = mx.createDocument()
        mx.readFromXmlFile(doc, str(path))
        doc.setDataLibrary(library)
        valid, error = doc.validate()
        missing = [n.getNamePath() for n in doc.traverseTree()
                   if isinstance(n, mx.Node) and not n.getNodeDef()]
        if not valid or missing:
            raise ValueError(f"{path} {error} unresolved nodes {missing}")
        count += 1
    if not count:
        raise ValueError("No MaterialX documents")
    print(f"MaterialX {mx.getVersionString()} validated {count} documents and resolved their node definitions")

if __name__ == '__main__':
    check(Path(sys.argv[1]) if len(sys.argv)>1 else Path(__file__).resolve().parents[1]/'examples/materialx')
