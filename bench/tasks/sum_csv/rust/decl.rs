#[derive(Debug, PartialEq)]
pub enum CsvErr { EmptyField, BadNumber, Overflow }
pub fn sum_csv(line: &str) -> Result<u32, CsvErr>
