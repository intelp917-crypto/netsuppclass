// A small three-page PDF for testing the reader: no library, no network.
//
//   node tools/sample-pdf.mjs .tmp/sample.pdf

import { writeFileSync } from 'node:fs';

const out = process.argv[2] || '.tmp/sample.pdf';

function page(number) {
  const text = `BT /F1 28 Tf 70 740 Td (NetSupp Classroom - page ${number}) Tj ET
BT /F1 14 Tf 70 700 Td (The class reads this page together.) Tj ET
BT /F1 14 Tf 70 676 Td (Teacher page ${number} of 3.) Tj ET`;
  return text;
}

const objects = [
  '<< /Type /Catalog /Pages 2 0 R >>',
  '<< /Type /Pages /Kids [3 0 R 5 0 R 7 0 R] /Count 3 >>',
  '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 9 0 R >> >> >>',
  `<< /Length ${page(1).length} >>\nstream\n${page(1)}\nendstream`,
  '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 6 0 R /Resources << /Font << /F1 9 0 R >> >> >>',
  `<< /Length ${page(2).length} >>\nstream\n${page(2)}\nendstream`,
  '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 8 0 R /Resources << /Font << /F1 9 0 R >> >> >>',
  `<< /Length ${page(3).length} >>\nstream\n${page(3)}\nendstream`,
  '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>',
];

let pdf = '%PDF-1.4\n';
const offsets = [];
for (const [index, body] of objects.entries()) {
  offsets.push(pdf.length);
  pdf += `${index + 1} 0 obj\n${body}\nendobj\n`;
}
const xref = pdf.length;
pdf += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n`;
for (const offset of offsets) {
  pdf += `${String(offset).padStart(10, '0')} 00000 n \n`;
}
pdf += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;

writeFileSync(out, pdf, 'latin1');
console.log(`wrote ${out}`);
