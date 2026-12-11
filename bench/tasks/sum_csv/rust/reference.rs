#[derive(Debug, PartialEq)]
pub enum CsvErr {
    EmptyField,
    BadNumber,
    Overflow,
}

fn parse_field(field: &str) -> Result<u32, CsvErr> {
    if field.is_empty() {
        return Err(CsvErr::EmptyField);
    }
    let mut acc: u32 = 0;
    for c in field.bytes() {
        if !c.is_ascii_digit() {
            return Err(CsvErr::BadNumber);
        }
        acc = acc
            .checked_mul(10)
            .and_then(|m| m.checked_add((c - b'0') as u32))
            .ok_or(CsvErr::Overflow)?;
    }
    Ok(acc)
}

pub fn sum_csv(line: &str) -> Result<u32, CsvErr> {
    if line.is_empty() {
        return Ok(0);
    }
    let mut total: u32 = 0;
    for field in line.split(',') {
        total = total.checked_add(parse_field(field)?).ok_or(CsvErr::Overflow)?;
    }
    Ok(total)
}
