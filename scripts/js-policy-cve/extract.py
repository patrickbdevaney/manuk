import re,html,glob,json,os
rows=[]
for f in sorted(glob.glob('/tmp/fl-j2a-mfsa/mfsa*.html')):
    mid=re.search(r'mfsa(\d{4}-\d{2,3})',f).group(1)
    t=open(f,encoding='utf-8',errors='replace').read()
    for m in re.finditer(r'<h4 id="(CVE-\d{4}-\d+)"[^>]*>(.*?)</h4>', t, re.S):
        title=html.unescape(re.sub(r'<[^>]+>','',m.group(2))).strip()
        title=re.sub(r'^#\s*','',title)
        title=title.split(':',1)[1].strip() if ':' in title else title
        # section for this CVE: from the h4 to the next </section>
        seg=t[m.end():t.find('</section>',m.end())]
        imp=re.search(r'level (\w+)',seg)
        rows.append({'cve':m.group(1),'mfsa':mid,'title':title,'impact':imp.group(1) if imp else ''})
json.dump(rows,open('cves.json','w'),indent=0)
print('total CVE entries',len(rows),'distinct',len({r['cve'] for r in rows}))
