- I want to create a markdown editor which i will use alongside obsidian. 
- I will restructure exisiting notes + create new notes using the editor
- My editing pattern is this:
	- I use folders to structure notes
	- I create a note like /protocol
	- Create other notes like /protocol/transmission control (alias will be TCP)
	- /protocol/user datagram (alias will be UDP)
	- Other notes like /protocol/transmission control/window size or /protocol/user datagram/restart etc
- I want to have a tree like structure so that i can navigate between notes
- A note may have a sibling note (in frontmatter: Sibling: [[User Datagram|UDP]])
- The markdown editor will also support Dataview like: 
```dataview
LIST
FROM [[]]
WHERE parent = this.file.link
```
will show every child notes. 
- More features to navigate the knowledge base will be developed gradually
- Prompt-derived requirement: in the tree view, the user can right-click a node to add a child node beneath that note or folder
